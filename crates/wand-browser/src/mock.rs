use std::time::Duration;

use crate::{Browser, BrowserError, Button, ElementState, LoadWait, OpenOptions, SelectBy};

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
}

#[derive(Debug, Default)]
pub struct MockBrowser {
    pub calls: Vec<BrowserCall>,
    pub read_value: String,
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
        Ok(())
    }

    async fn goto(&mut self, url: &str, wait: LoadWait) -> Result<(), BrowserError> {
        self.calls.push(BrowserCall::Goto {
            url: url.to_owned(),
            idle: matches!(wait, LoadWait::Idle),
        });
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
}
