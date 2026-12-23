//! An embedded web page shown in a workspace tab.
//!
//! macOS composites a `WKWebView` through GPUI's native view support, so GPUI
//! content such as dialogs and menus is still painted above the page. Windows
//! embeds a WebView2 child window and keeps it in sync with the page element's
//! bounds.

use gpui::{AnyElement, IntoElement};

/// The conference deadline site shown by the ccfddl workspace page.
pub const CCFDDL_URL: &str = "https://ccfddl.com/";

#[cfg(target_os = "macos")]
mod platform {
    use super::*;
    use anyhow::{Context as _, anyhow};
    use gpui::{App, Window};
    use objc2::MainThreadMarker;
    use objc2::rc::Retained;
    use objc2_foundation::{NSString, NSURL, NSURLRequest};
    use objc2_web_kit::WKWebView;
    use std::ptr::NonNull;

    pub const SUPPORTED: bool = true;

    pub struct WebPage {
        view: gpui::NativeView,
        // GPUI retains the NSView for as long as `view` lives. Keep the typed
        // handle too so the web view is not released between the two owners.
        _web_view: Retained<WKWebView>,
    }

    impl WebPage {
        pub fn new(window: &mut Window, cx: &mut App, url: &str) -> anyhow::Result<Self> {
            let mtm =
                MainThreadMarker::new().context("WKWebView must be created on the main thread")?;
            // SAFETY: `WKWebView::new` runs on the main thread. The view is
            // still detached from every view hierarchy, which is what
            // `NativeView::new` requires.
            let web_view = unsafe { WKWebView::new(mtm) };
            let url = NSString::from_str(url);
            let url = NSURL::URLWithString(&url).ok_or_else(|| anyhow!("invalid web page URL"))?;
            let request = NSURLRequest::requestWithURL(&url);
            // SAFETY: The web view is live and this runs on the main thread.
            let _ = unsafe { web_view.loadRequest(&request) };
            let pointer = NonNull::from(&*web_view).cast();
            // SAFETY: `pointer` is a live WKWebView, an NSView, that is not in
            // another view hierarchy. GPUI owns its frame and visibility.
            let view = unsafe { gpui::NativeView::new(pointer, window, cx) }
                .context("could not attach the web view to the window")?;
            Ok(Self {
                view,
                _web_view: web_view,
            })
        }

        pub fn element(&self, _visible: bool) -> AnyElement {
            self.view.clone().into_any_element()
        }

        /// GPUI hides a native view whenever its element is not painted, so
        /// the page needs no explicit visibility handling.
        pub fn set_visible(&self, _visible: bool) {}
    }
}

#[cfg(target_os = "windows")]
mod platform {
    use super::*;
    use anyhow::Result;
    use gpui::{App, Bounds, Pixels, Styled as _, Window};
    use std::cell::Cell;
    use std::rc::Rc;

    pub const SUPPORTED: bool = true;

    pub struct WebPage {
        inner: Rc<Inner>,
    }

    struct Inner {
        webview: wry::WebView,
        bounds: Cell<Option<(f32, f32, f32, f32)>>,
        visible: Cell<bool>,
    }

    impl Inner {
        fn show(&self) {
            if !self.visible.replace(true) {
                let _ = self.webview.set_visible(true);
            }
        }

        fn hide(&self) {
            if self.visible.replace(false) {
                let _ = self.webview.set_visible(false);
            }
        }

        fn place(&self, bounds: Bounds<Pixels>) {
            let next = (
                bounds.origin.x.as_f32(),
                bounds.origin.y.as_f32(),
                bounds.size.width.as_f32(),
                bounds.size.height.as_f32(),
            );
            if next.2 <= 0.0 || next.3 <= 0.0 {
                return;
            }
            if self.bounds.get() != Some(next) {
                let _ = self.webview.set_bounds(wry::Rect {
                    position: wry::dpi::LogicalPosition::new(next.0 as f64, next.1 as f64).into(),
                    size: wry::dpi::LogicalSize::new(next.2 as f64, next.3 as f64).into(),
                });
                self.bounds.set(Some(next));
            }
        }
    }

    impl WebPage {
        pub fn new(window: &mut Window, _cx: &mut App, url: &str) -> Result<Self> {
            let webview = wry::WebViewBuilder::new()
                .with_url(url)
                .with_visible(false)
                .with_focused(false)
                .build_as_child(window)?;
            Ok(Self {
                inner: Rc::new(Inner {
                    webview,
                    bounds: Cell::new(None),
                    visible: Cell::new(false),
                }),
            })
        }

        pub fn element(&self, visible: bool) -> AnyElement {
            let inner = self.inner.clone();
            gpui::canvas(
                |_bounds, _window, _cx| {},
                move |bounds, _, _window, _cx| {
                    inner.place(bounds);
                    if visible {
                        inner.show();
                    } else {
                        inner.hide();
                    }
                },
            )
            .size_full()
            .into_any_element()
        }

        pub fn set_visible(&self, visible: bool) {
            if visible {
                // The canvas shows the page once it knows where to put it.
                if self.inner.bounds.get().is_some() {
                    self.inner.show();
                }
            } else {
                self.inner.hide();
            }
        }
    }
}

#[cfg(not(any(target_os = "macos", target_os = "windows")))]
mod platform {
    use super::*;
    use anyhow::{Result, anyhow};
    use gpui::{App, Window};

    pub const SUPPORTED: bool = false;

    pub struct WebPage;

    impl WebPage {
        pub fn new(_window: &mut Window, _cx: &mut App, _url: &str) -> Result<Self> {
            Err(anyhow!(
                "embedded web pages are not supported on this platform"
            ))
        }

        pub fn element(&self, _visible: bool) -> AnyElement {
            gpui::div().into_any_element()
        }

        pub fn set_visible(&self, _visible: bool) {}
    }
}

pub use platform::{SUPPORTED, WebPage};
