use super::*;
use std::fmt;

/// The browser page: the address it stands at, and what came of drawing it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Browser {
    /// The address the page stands at, as it was typed.
    pub url: String,
    /// What the module beside the recovery drew of it; none until it has
    /// been asked, and the page says it is drawing.
    pub page: Option<Result<Picture, String>>,
}

/// A page as the browser module drew it: the picture it wrote, for the
/// browser page to show at the screen's size.
#[derive(Clone, PartialEq, Eq)]
pub struct Picture {
    pub png: Vec<u8>,
}

impl fmt::Debug for Picture {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Picture({} bytes)", self.png.len())
    }
}

impl App {
    /// The page the browser module drew, or why it drew none.
    pub fn set_page(&mut self, page: Result<Vec<u8>, String>) {
        if let Some(browser) = &mut self.state.browser {
            browser.page = Some(page.map(|png| Picture { png }));
        }
        self.refresh();
    }
}
