#[derive(Debug, Clone, PartialEq, Eq)]
pub struct A11yQuery {
    pub name: String,
    pub role: Option<String>,
    pub app: Option<String>,
    pub index: usize,
    pub exact: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ClickVia {
    Auto,
    Action,
    Mouse,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct A11yElement {
    pub name: String,
    pub role: String,
    pub app: String,
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
    pub enabled: bool,
    pub focused: bool,
    pub actions: Vec<String>,
    pub text: String,
    pub bus_name: String,
    pub path: String,
}

impl A11yElement {
    pub fn cx(&self) -> i32 {
        self.x + self.w / 2
    }

    pub fn cy(&self) -> i32 {
        self.y + self.h / 2
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct A11yNode {
    pub element: A11yElement,
    pub children: Vec<A11yNode>,
}

pub fn match_nodes(nodes: &[A11yNode], query: &A11yQuery) -> Vec<A11yElement> {
    let mut out = Vec::new();
    let mut queue: Vec<&A11yNode> = nodes.iter().collect();
    let mut index = 0;
    while index < queue.len() {
        let node = queue[index];
        index += 1;
        if matches_query(&node.element, query) {
            out.push(node.element.clone());
        }
        queue.extend(node.children.iter());
    }
    out
}

pub fn matches_query(element: &A11yElement, query: &A11yQuery) -> bool {
    if let Some(app) = &query.app
        && !element.app.eq_ignore_ascii_case(app)
    {
        return false;
    }
    if let Some(role) = &query.role
        && !element.role.eq_ignore_ascii_case(role)
    {
        return false;
    }
    if query.name.is_empty() {
        return true;
    }
    if query.exact {
        element.name == query.name
    } else {
        element
            .name
            .to_ascii_lowercase()
            .contains(&query.name.to_ascii_lowercase())
    }
}

pub fn flatten(nodes: &[A11yNode], app: Option<&str>) -> Vec<A11yElement> {
    let query = A11yQuery {
        name: String::new(),
        role: None,
        app: app.map(str::to_owned),
        index: 0,
        exact: false,
    };
    match_nodes(nodes, &query)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn node(name: &str, role: &str, app: &str) -> A11yNode {
        A11yNode {
            element: A11yElement {
                name: name.to_owned(),
                role: role.to_owned(),
                app: app.to_owned(),
                x: 1,
                y: 2,
                w: 10,
                h: 8,
                enabled: true,
                focused: false,
                actions: vec!["click".to_owned()],
                text: name.to_owned(),
                bus_name: String::new(),
                path: String::new(),
            },
            children: Vec::new(),
        }
    }

    #[test]
    fn recorded_tree_matches_name_role_app_and_index() {
        let tree = vec![A11yNode {
            element: node("Kate", "application", "Kate").element,
            children: vec![
                node("Save", "button", "Kate"),
                node("Save As", "button", "Kate"),
                node("Cancel", "button", "Kate"),
            ],
        }];
        let hits = match_nodes(
            &tree,
            &A11yQuery {
                name: "Save".to_owned(),
                role: Some("button".to_owned()),
                app: Some("Kate".to_owned()),
                index: 0,
                exact: false,
            },
        );
        assert_eq!(hits.len(), 2);
        assert_eq!(hits[0].name, "Save");
        let exact = match_nodes(
            &tree,
            &A11yQuery {
                name: "Save".to_owned(),
                role: Some("BUTTON".to_owned()),
                app: None,
                index: 0,
                exact: true,
            },
        );
        assert_eq!(exact.len(), 1);
        let miss = match_nodes(
            &tree,
            &A11yQuery {
                name: "Print".to_owned(),
                role: None,
                app: Some("Kate".to_owned()),
                index: 0,
                exact: false,
            },
        );
        assert!(miss.is_empty());
        assert_eq!(flatten(&tree, Some("Other")).len(), 0);
        let role_miss = match_nodes(
            &tree,
            &A11yQuery {
                name: "Save".to_owned(),
                role: Some("label".to_owned()),
                app: None,
                index: 0,
                exact: false,
            },
        );
        assert!(role_miss.is_empty());
        let index_miss = match_nodes(
            &tree,
            &A11yQuery {
                name: "Save".to_owned(),
                role: None,
                app: None,
                index: 9,
                exact: true,
            },
        );
        assert!(index_miss.get(9).is_none());
        assert_eq!(index_miss.len(), 1);
        let nested = vec![A11yNode {
            element: node("App", "application", "App").element,
            children: vec![
                A11yNode {
                    element: node("Group", "panel", "App").element,
                    children: vec![node("Save", "button", "App")],
                },
                node("Save", "button", "App"),
            ],
        }];
        let ordered = match_nodes(
            &nested,
            &A11yQuery {
                name: "Save".to_owned(),
                role: None,
                app: None,
                index: 0,
                exact: true,
            },
        );
        assert_eq!(ordered.len(), 2);
        assert_eq!(ordered[0].name, "Save");
        assert_eq!(ordered[0].role, "button");
        assert_eq!(flatten(&nested, None)[2].name, "Save");
    }
}
