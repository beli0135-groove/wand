use std::time::Duration;

use crate::{
    Browser, BrowserError, Button, ElementState, LoadWait, OpenOptions, SelectBy,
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
}

#[derive(Debug, Default)]
pub struct MockBrowser {
    pub calls: Vec<BrowserCall>,
    pub read_value: String,
    pub eval_value: String,
    pub page_open: bool,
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
