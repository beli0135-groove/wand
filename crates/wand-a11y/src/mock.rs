use crate::tree::{A11yElement, A11yNode, A11yQuery, ClickVia, flatten, match_nodes};
use crate::{A11yControl, A11yError, ClickResult};

#[derive(Debug)]
pub struct MockA11y {
    pub tree: Vec<A11yNode>,
    pub clicks: Vec<String>,
    pub typed: Vec<(String, String)>,
    pub editable: bool,
}

impl Default for MockA11y {
    fn default() -> Self {
        Self {
            tree: Vec::new(),
            clicks: Vec::new(),
            typed: Vec::new(),
            editable: true,
        }
    }
}

impl MockA11y {
    pub fn with_tree(tree: Vec<A11yNode>) -> Self {
        Self {
            tree,
            clicks: Vec::new(),
            typed: Vec::new(),
            editable: true,
        }
    }
}

impl A11yControl for MockA11y {
    async fn find(&mut self, query: &A11yQuery) -> Result<Option<A11yElement>, A11yError> {
        Ok(match_nodes(&self.tree, query).into_iter().nth(query.index))
    }

    async fn list(&mut self, app: Option<&str>) -> Result<Vec<A11yElement>, A11yError> {
        Ok(flatten(&self.tree, app))
    }

    async fn click(
        &mut self,
        element: &A11yElement,
        via: ClickVia,
    ) -> Result<ClickResult, A11yError> {
        self.clicks.push(element.name.clone());
        let has_action = element
            .actions
            .iter()
            .any(|name| matches!(name.as_str(), "click" | "press" | "activate"));
        match via {
            ClickVia::Action if !has_action => Err(A11yError::new("element has no click action")),
            ClickVia::Mouse => Ok(ClickResult::NeedMouse {
                x: element.cx(),
                y: element.cy(),
            }),
            ClickVia::Auto | ClickVia::Action if has_action => Ok(ClickResult::Action),
            ClickVia::Auto | ClickVia::Action => Ok(ClickResult::NeedMouse {
                x: element.cx(),
                y: element.cy(),
            }),
        }
    }

    async fn set_text(&mut self, element: &A11yElement, text: &str) -> Result<bool, A11yError> {
        self.typed.push((element.name.clone(), text.to_owned()));
        Ok(self.editable)
    }

    async fn read(&mut self, element: &A11yElement) -> Result<String, A11yError> {
        if element.text.is_empty() {
            Ok(element.name.clone())
        } else {
            Ok(element.text.clone())
        }
    }
}
