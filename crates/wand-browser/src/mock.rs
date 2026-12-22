use std::time::Duration;

use crate::{
    Browser, BrowserError, Button, ElementState, LoadWait, OpenOptions, SelectBy, TabInfo,
    prepare_screenshot,
};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BrowserCall {
    Open {
        headless: bool,
        attach: Option<String>,
    },
    Close,
    Goto {
        url: String,
        idle: bool,
    },
    Click {
        selector: String,
        button: Button,
        count: u8,
    },
    Fill {
        selector: String,
        text: String,
    },
    Wait {
        selector: String,
        state: ElementState,
    },
    Read {
        selector: String,
        attr: Option<String>,
    },
    Select {
        selector: String,
        value: String,
        by: SelectBy,
    },
    Type {
        selector: String,
        text: String,
        delay_ms: u128,
    },
    Press {
        key: String,
        selector: Option<String>,
    },
    Screenshot {
        path: String,
        selector: Option<String>,
    },
    Eval {
        source: String,
    },
    Move {
        selector: String,
        human: bool,
        offset: Option<(i32, i32)>,
    },
    BringToFront,
    Exists {
        selector: String,
        state: ElementState,
    },
    Tabs,
    SwitchIndex {
        index: i64,
    },
    SwitchTitle {
        title: String,
    },
    SwitchUrl {
        url: String,
    },
    NewTab {
        url: String,
    },
    CloseTab,
    Frame {
        selector: Option<String>,
    },
    Dialog {
        accept: bool,
        prompt: Option<String>,
    },
    Upload {
        selector: String,
        paths: Vec<String>,
    },
    Download {
        dir: Option<String>,
    },
}

#[derive(Debug)]
pub struct MockBrowser {
    pub calls: Vec<BrowserCall>,
    pub read_value: String,
    pub eval_value: String,
    pub eval_json: serde_json::Value,
    pub exists_value: bool,
    pub page_open: bool,
    pub tabs: Vec<TabInfo>,
    pub download_path: String,
    pub frame_error: Option<String>,
    pub download_error: Option<String>,
}

impl Default for MockBrowser {
    fn default() -> Self {
        Self {
            calls: Vec::new(),
            read_value: String::new(),
            eval_value: String::new(),
            eval_json: serde_json::Value::Null,
            exists_value: true,
            page_open: false,
            tabs: vec![TabInfo {
                index: 0,
                title: "Mock".to_owned(),
                url: "about:blank".to_owned(),
                active: true,
            }],
            download_path: "/tmp/wand-download".to_owned(),
            frame_error: None,
            download_error: None,
        }
    }
}

impl Browser for MockBrowser {
    async fn open(&mut self, options: OpenOptions) -> Result<(), BrowserError> {
        self.calls.push(BrowserCall::Open {
            headless: options.headless,
            attach: options.attach,
        });
        Ok(())
    }

    async fn close(&mut self) -> Result<(), BrowserError> {
        self.calls.push(BrowserCall::Close);
        self.page_open = false;
        Ok(())
    }

    async fn goto(&mut self, url: &str, wait: LoadWait) -> Result<(), BrowserError> {
        self.calls.push(BrowserCall::Goto {
            url: url.to_owned(),
            idle: matches!(wait, LoadWait::Idle),
        });
        self.page_open = true;
        Ok(())
    }

    async fn click(
        &mut self,
        selector: &str,
        button: Button,
        count: u8,
        _timeout: Duration,
    ) -> Result<(), BrowserError> {
        self.calls.push(BrowserCall::Click {
            selector: selector.to_owned(),
            button,
            count,
        });
        Ok(())
    }

    async fn fill(
        &mut self,
        selector: &str,
        text: &str,
        _timeout: Duration,
    ) -> Result<(), BrowserError> {
        self.calls.push(BrowserCall::Fill {
            selector: selector.to_owned(),
            text: text.to_owned(),
        });
        Ok(())
    }

    async fn wait_for(
        &mut self,
        selector: &str,
        state: ElementState,
        _timeout: Duration,
    ) -> Result<(), BrowserError> {
        self.calls.push(BrowserCall::Wait {
            selector: selector.to_owned(),
            state,
        });
        Ok(())
    }

    async fn read(
        &mut self,
        selector: &str,
        attr: Option<&str>,
        _timeout: Duration,
    ) -> Result<String, BrowserError> {
        self.calls.push(BrowserCall::Read {
            selector: selector.to_owned(),
            attr: attr.map(str::to_owned),
        });
        Ok(self.read_value.clone())
    }

    async fn select(
        &mut self,
        selector: &str,
        value: &str,
        by: SelectBy,
        _timeout: Duration,
    ) -> Result<(), BrowserError> {
        self.calls.push(BrowserCall::Select {
            selector: selector.to_owned(),
            value: value.to_owned(),
            by,
        });
        Ok(())
    }

    async fn type_text(
        &mut self,
        selector: &str,
        text: &str,
        delay: Duration,
    ) -> Result<(), BrowserError> {
        self.require_page()?;
        self.calls.push(BrowserCall::Type {
            selector: selector.to_owned(),
            text: text.to_owned(),
            delay_ms: delay.as_millis(),
        });
        Ok(())
    }

    async fn press(&mut self, key: &str, selector: Option<&str>) -> Result<(), BrowserError> {
        self.require_page()?;
        self.calls.push(BrowserCall::Press {
            key: key.to_owned(),
            selector: selector.map(str::to_owned),
        });
        Ok(())
    }

    async fn screenshot(&mut self, path: &str, selector: Option<&str>) -> Result<(), BrowserError> {
        self.require_page()?;
        prepare_screenshot(path)?;
        self.calls.push(BrowserCall::Screenshot {
            path: path.to_owned(),
            selector: selector.map(str::to_owned),
        });
        Ok(())
    }

    async fn eval(&mut self, source: &str) -> Result<String, BrowserError> {
        self.require_page()?;
        self.calls.push(BrowserCall::Eval {
            source: source.to_owned(),
        });
        Ok(self.eval_value.clone())
    }

    async fn eval_json_value(&mut self, source: &str) -> Result<serde_json::Value, BrowserError> {
        self.require_page()?;
        self.calls.push(BrowserCall::Eval {
            source: source.to_owned(),
        });
        if self.eval_json.is_null() && !self.eval_value.is_empty() {
            Ok(serde_json::Value::String(self.eval_value.clone()))
        } else {
            Ok(self.eval_json.clone())
        }
    }

    async fn exists(
        &mut self,
        selector: &str,
        state: ElementState,
        _timeout: Duration,
    ) -> Result<bool, BrowserError> {
        self.require_page()?;
        self.calls.push(BrowserCall::Exists {
            selector: selector.to_owned(),
            state,
        });
        Ok(self.exists_value)
    }

    async fn move_to(
        &mut self,
        selector: &str,
        human: bool,
        offset: Option<(i32, i32)>,
    ) -> Result<(), BrowserError> {
        self.require_page()?;
        self.calls.push(BrowserCall::Move {
            selector: selector.to_owned(),
            human,
            offset,
        });
        Ok(())
    }

    async fn bring_to_front(&mut self) -> Result<(), BrowserError> {
        self.require_page()?;
        self.calls.push(BrowserCall::BringToFront);
        Ok(())
    }

    async fn tabs(&mut self) -> Result<Vec<TabInfo>, BrowserError> {
        self.require_page()?;
        self.calls.push(BrowserCall::Tabs);
        Ok(self.tabs.clone())
    }

    async fn switch_tab_index(&mut self, index: i64) -> Result<(), BrowserError> {
        self.require_page()?;
        self.calls.push(BrowserCall::SwitchIndex { index });
        if self.tabs.iter().any(|tab| tab.index == index) {
            Ok(())
        } else {
            Err(BrowserError::new(format!("no tab matching {index}")))
        }
    }

    async fn switch_tab_title(&mut self, title: &str) -> Result<(), BrowserError> {
        self.require_page()?;
        self.calls.push(BrowserCall::SwitchTitle {
            title: title.to_owned(),
        });
        if self.tabs.iter().any(|tab| tab.title.contains(title)) {
            Ok(())
        } else {
            Err(BrowserError::new(format!("no tab matching {title}")))
        }
    }

    async fn switch_tab_url(&mut self, url: &str) -> Result<(), BrowserError> {
        self.require_page()?;
        self.calls.push(BrowserCall::SwitchUrl {
            url: url.to_owned(),
        });
        if self.tabs.iter().any(|tab| tab.url.contains(url)) {
            Ok(())
        } else {
            Err(BrowserError::new(format!("no tab matching {url}")))
        }
    }

    async fn new_tab(&mut self, url: &str) -> Result<(), BrowserError> {
        self.require_page()?;
        self.calls.push(BrowserCall::NewTab {
            url: url.to_owned(),
        });
        Ok(())
    }

    async fn close_tab(&mut self) -> Result<(), BrowserError> {
        self.require_page()?;
        self.calls.push(BrowserCall::CloseTab);
        Ok(())
    }

    async fn frame(&mut self, selector: Option<&str>) -> Result<(), BrowserError> {
        self.require_page()?;
        self.calls.push(BrowserCall::Frame {
            selector: selector.map(str::to_owned),
        });
        if let Some(message) = &self.frame_error {
            return Err(BrowserError::new(message.clone()));
        }
        Ok(())
    }

    async fn set_dialog_policy(
        &mut self,
        accept: bool,
        prompt: Option<&str>,
    ) -> Result<(), BrowserError> {
        self.require_page()?;
        self.calls.push(BrowserCall::Dialog {
            accept,
            prompt: prompt.map(str::to_owned),
        });
        Ok(())
    }

    async fn upload(&mut self, selector: &str, paths: &[String]) -> Result<(), BrowserError> {
        self.require_page()?;
        self.calls.push(BrowserCall::Upload {
            selector: selector.to_owned(),
            paths: paths.to_vec(),
        });
        Ok(())
    }

    async fn wait_download(
        &mut self,
        dir: Option<&str>,
        _timeout: Duration,
    ) -> Result<String, BrowserError> {
        self.require_page()?;
        self.calls.push(BrowserCall::Download {
            dir: dir.map(str::to_owned),
        });
        if let Some(message) = &self.download_error {
            return Err(BrowserError::new(message.clone()));
        }
        Ok(self.download_path.clone())
    }
}

impl MockBrowser {
    fn require_page(&self) -> Result<(), BrowserError> {
        if self.page_open {
            Ok(())
        } else {
            Err(BrowserError::new("no page is open"))
        }
    }
}
