use std::time::Duration;

use atspi::AccessibilityConnection;
use atspi::proxy::accessible::{AccessibleProxy, ObjectRefExt};
use atspi::proxy::proxy_ext::ProxyExt;
use atspi::{CoordType, State};
use tokio::time::timeout;

use crate::tree::{A11yElement, A11yNode, A11yQuery, ClickVia, match_nodes};
use crate::{A11yControl, A11yError, ClickResult};

const CALL_TIMEOUT: Duration = Duration::from_secs(2);
const MAX_DEPTH: usize = 64;
const MAX_NODES: usize = 20_000;

pub struct LiveA11y {
    connection: AccessibilityConnection,
}

impl LiveA11y {
    pub async fn connect() -> Result<Self, A11yError> {
        let connection = timeout(CALL_TIMEOUT, AccessibilityConnection::new())
            .await
            .map_err(|_| A11yError::new("accessibility bus timed out"))?
            .map_err(|err| A11yError::new(format!("accessibility bus is not available: {err}")))?;
        Ok(Self { connection })
    }

    async fn tree(&self) -> Result<Vec<A11yNode>, A11yError> {
        let root = timed(self.connection.root_accessible_on_registry()).await?;
        let children = timed(root.get_children()).await?;
        let mut nodes = Vec::new();
        let mut seen = 0usize;
        for child in children {
            if child.is_null() {
                continue;
            }
            if let Some(node) = self.walk_bfs(&child, &mut seen).await? {
                nodes.push(node);
            }
            if seen >= MAX_NODES {
                break;
            }
        }
        Ok(nodes)
    }

    async fn walk_bfs(
        &self,
        root: &atspi::ObjectRefOwned,
        seen: &mut usize,
    ) -> Result<Option<A11yNode>, A11yError> {
        let mut nodes = Vec::new();
        let mut child_ids: Vec<Vec<usize>> = Vec::new();
        let mut queue: std::collections::VecDeque<(
            atspi::ObjectRefOwned,
            usize,
            String,
            Option<usize>,
        )> = std::collections::VecDeque::from([(root.clone(), 0usize, String::new(), None)]);
        while let Some((object, depth, app, parent)) = queue.pop_front() {
            if depth > MAX_DEPTH || *seen >= MAX_NODES {
                continue;
            }
            *seen += 1;
            let proxy = timed(object.as_accessible_proxy(self.connection.connection())).await?;
            let name = timed(proxy.name()).await.unwrap_or_default();
            let role = timed(proxy.get_role_name())
                .await
                .unwrap_or_else(|_| "unknown".to_owned());
            let app_name = if depth == 0 {
                name.clone()
            } else {
                app.clone()
            };
            let (x, y, w, h) = extents(&proxy).await;
            let states = timed(proxy.get_state()).await.ok();
            let enabled = states
                .as_ref()
                .is_some_and(|set| set.contains(State::Enabled) || set.contains(State::Sensitive));
            let focused = states
                .as_ref()
                .is_some_and(|set| set.contains(State::Focused));
            let actions = action_names(&proxy).await;
            let text = read_label(&proxy, &name).await;
            let index = nodes.len();
            nodes.push(A11yNode {
                element: A11yElement {
                    name,
                    role,
                    app: app_name.clone(),
                    x,
                    y,
                    w,
                    h,
                    enabled,
                    focused,
                    actions,
                    text,
                    bus_name: object.name_as_str().unwrap_or_default().to_owned(),
                    path: object.path_as_str().to_owned(),
                },
                children: Vec::new(),
            });
            child_ids.push(Vec::new());
            if let Some(parent) = parent {
                child_ids[parent].push(index);
            }
            if depth < MAX_DEPTH
                && let Ok(refs) = timed(proxy.get_children()).await
            {
                for child in refs {
                    if child.is_null() {
                        continue;
                    }
                    queue.push_back((child, depth + 1, app_name.clone(), Some(index)));
                }
            }
        }
        for index in (0..nodes.len()).rev() {
            let children = child_ids[index]
                .iter()
                .map(|child| nodes[*child].clone())
                .collect();
            nodes[index].children = children;
        }
        Ok(nodes.into_iter().next())
    }

    async fn proxy_for(&self, element: &A11yElement) -> Result<AccessibleProxy<'_>, A11yError> {
        let destination = zbus::names::BusName::try_from(element.bus_name.clone())
            .map_err(|err| A11yError::new(err.to_string()))?;
        let path = zbus::zvariant::ObjectPath::try_from(element.path.clone())
            .map_err(|err| A11yError::new(err.to_string()))?;
        AccessibleProxy::builder(self.connection.connection())
            .destination(destination)
            .map_err(|err| A11yError::new(err.to_string()))?
            .path(path)
            .map_err(|err| A11yError::new(err.to_string()))?
            .build()
            .await
            .map_err(|err| A11yError::new(err.to_string()))
    }
}

impl A11yControl for LiveA11y {
    async fn find(&mut self, query: &A11yQuery) -> Result<Option<A11yElement>, A11yError> {
        let tree = self.tree().await?;
        Ok(match_nodes(&tree, query).into_iter().nth(query.index))
    }

    async fn list(&mut self, app: Option<&str>) -> Result<Vec<A11yElement>, A11yError> {
        let tree = self.tree().await?;
        Ok(crate::tree::flatten(&tree, app))
    }

    async fn click(
        &mut self,
        element: &A11yElement,
        via: ClickVia,
    ) -> Result<ClickResult, A11yError> {
        if via != ClickVia::Mouse {
            let proxy = self.proxy_for(element).await?;
            if let Ok(proxies) = timed(proxy.proxies()).await
                && let Ok(action) = proxies.action().await
                && let Ok(actions) = timed(action.get_actions()).await
            {
                for (index, item) in actions.iter().enumerate() {
                    let name = item.name.to_ascii_lowercase();
                    if matches!(name.as_str(), "click" | "press" | "activate") {
                        let ok = timed(action.do_action(index as i32)).await?;
                        if ok {
                            return Ok(ClickResult::Action);
                        }
                    }
                }
            }
            if via == ClickVia::Action {
                return Err(A11yError::new("element has no click action"));
            }
        }
        Ok(ClickResult::NeedMouse {
            x: element.cx(),
            y: element.cy(),
        })
    }

    async fn set_text(&mut self, element: &A11yElement, text: &str) -> Result<bool, A11yError> {
        let proxy = self.proxy_for(element).await?;
        let Ok(proxies) = timed(proxy.proxies()).await else {
            return Ok(false);
        };
        let Ok(editable) = proxies.editable_text().await else {
            return Ok(false);
        };
        timed(editable.set_text_contents(text)).await
    }

    async fn read(&mut self, element: &A11yElement) -> Result<String, A11yError> {
        let proxy = self.proxy_for(element).await?;
        if let Some(text) = read_text(&proxy).await {
            return Ok(text);
        }
        Ok(read_label(&proxy, &element.name).await)
    }
}

async fn timed<T, E, F>(future: F) -> Result<T, A11yError>
where
    E: std::fmt::Display,
    F: std::future::Future<Output = Result<T, E>>,
{
    timeout(CALL_TIMEOUT, future)
        .await
        .map_err(|_| A11yError::new("accessibility call timed out"))?
        .map_err(|err| A11yError::new(err.to_string()))
}

async fn extents(proxy: &AccessibleProxy<'_>) -> (i32, i32, i32, i32) {
    let Ok(proxies) = timed(proxy.proxies()).await else {
        return (0, 0, 0, 0);
    };
    let Ok(component) = proxies.component().await else {
        return (0, 0, 0, 0);
    };
    timed(component.get_extents(CoordType::Screen))
        .await
        .unwrap_or((0, 0, 0, 0))
}

async fn action_names(proxy: &AccessibleProxy<'_>) -> Vec<String> {
    let Ok(proxies) = timed(proxy.proxies()).await else {
        return Vec::new();
    };
    let Ok(action) = proxies.action().await else {
        return Vec::new();
    };
    timed(action.get_actions())
        .await
        .map(|items| items.into_iter().map(|item| item.name).collect())
        .unwrap_or_default()
}

async fn read_text(proxy: &AccessibleProxy<'_>) -> Option<String> {
    let proxies = timed(proxy.proxies()).await.ok()?;
    let text = proxies.text().await.ok()?;
    let count = timed(text.character_count()).await.ok()?;
    timed(text.get_text(0, count)).await.ok()
}

async fn read_label(proxy: &AccessibleProxy<'_>, fallback: &str) -> String {
    if let Some(text) = read_text(proxy).await
        && !text.is_empty()
    {
        return text;
    }
    if let Ok(name) = timed(proxy.name()).await
        && !name.is_empty()
    {
        return name;
    }
    if let Ok(description) = timed(proxy.description()).await
        && !description.is_empty()
    {
        return description;
    }
    fallback.to_owned()
}

pub fn a11y_bus_status() -> String {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build();
    let Ok(runtime) = runtime else {
        return "unavailable".to_owned();
    };
    match runtime.block_on(async {
        timeout(
            CALL_TIMEOUT,
            atspi::connection::read_session_accessibility(),
        )
        .await
    }) {
        Ok(Ok(true)) => "enabled".to_owned(),
        Ok(Ok(false)) => "disabled".to_owned(),
        _ => "unavailable".to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[ignore = "talks to the AT-SPI bus only when WAND_ATSPI=1"]
    fn live_bus_lists_when_requested() {
        if std::env::var("WAND_ATSPI").ok().as_deref() != Some("1") {
            return;
        }
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("runtime");
        runtime.block_on(async {
            let mut live = LiveA11y::connect().await.expect("a11y bus");
            let _ = live.list(None).await.expect("list");
        });
    }
}
