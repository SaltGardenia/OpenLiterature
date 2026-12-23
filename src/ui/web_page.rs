//! An embedded web page shown in a workspace tab.
//!
//! macOS composites a `WKWebView` through GPUI's native view support, so GPUI
//! content such as dialogs and menus is still painted above the page. Windows
//! embeds a WebView2 child window and keeps it in sync with the page element's
//! bounds.
//!
//! A page may inject a script into the document and talk back to the app
//! through `window.ipc.postMessage(JSON.stringify(...))`.

use gpui::{AnyElement, IntoElement};

/// The conference deadline site shown by the ccfddl workspace page.
pub const CCFDDL_URL: &str = "https://ccfddl.com/";

pub use platform::SUPPORTED;

pub struct WebPage {
    inner: platform::EmbeddedPage,
    messages: async_channel::Receiver<String>,
}

impl WebPage {
    /// Creates a page and a channel for messages posted by its injected script.
    pub fn new(
        window: &mut gpui::Window,
        cx: &mut gpui::App,
        url: &str,
        script: Option<&str>,
    ) -> anyhow::Result<Self> {
        let (sender, messages) = async_channel::unbounded();
        let inner = platform::EmbeddedPage::new(window, cx, url, script, sender)?;
        Ok(Self { inner, messages })
    }

    pub fn messages(&self) -> async_channel::Receiver<String> {
        self.messages.clone()
    }

    pub fn element(&self, visible: bool) -> AnyElement {
        self.inner.element(visible)
    }

    pub fn set_visible(&self, visible: bool) {
        self.inner.set_visible(visible);
    }

    /// Runs JavaScript in the page. Errors are ignored: a navigation may have
    /// replaced the document before a result arrives.
    pub fn evaluate_script(&self, script: &str) {
        self.inner.evaluate_script(script);
    }
}

#[cfg(target_os = "macos")]
mod platform {
    use super::*;
    use anyhow::{Context as _, anyhow};
    use block2::RcBlock;
    use gpui::{AnyElement, App, Window};
    use objc2::MainThreadMarker;
    use objc2::rc::{Allocated, Retained};
    use objc2::runtime::{AnyClass, AnyObject, ClassBuilder, Sel};
    use objc2::{class, msg_send, sel};
    use objc2_foundation::{NSRect, NSString, NSURL, NSURLRequest};
    use std::ffi::{CStr, CString, c_char, c_void};
    use std::ptr::NonNull;
    use std::sync::OnceLock;

    pub const SUPPORTED: bool = true;

    pub struct EmbeddedPage {
        view: gpui::NativeView,
        web_view: Retained<AnyObject>,
    }

    impl EmbeddedPage {
        pub fn new(
            window: &mut Window,
            cx: &mut App,
            url: &str,
            script: Option<&str>,
            messages: async_channel::Sender<String>,
        ) -> anyhow::Result<Self> {
            let _mtm =
                MainThreadMarker::new().context("WKWebView must be created on the main thread")?;
            // SAFETY: The web view is created on the main thread and is not in
            // another view hierarchy.
            let web_view = unsafe { create_webview(script, messages) };
            let url = NSString::from_str(url);
            let url = NSURL::URLWithString(&url).ok_or_else(|| anyhow!("invalid web page URL"))?;
            let request = NSURLRequest::requestWithURL(&url);
            // SAFETY: The web view is live and this runs on the main thread.
            let _: *mut AnyObject = unsafe { msg_send![&*web_view, loadRequest: &*request] };
            let pointer = NonNull::from(&*web_view).cast();
            // SAFETY: `pointer` is a live WKWebView, an NSView, that is not in
            // another view hierarchy. GPUI owns its frame and visibility.
            let view = unsafe { gpui::NativeView::new(pointer, window, cx) }
                .context("could not attach the web view to the window")?;
            Ok(Self { view, web_view })
        }

        pub fn element(&self, _visible: bool) -> AnyElement {
            self.view.clone().into_any_element()
        }

        /// GPUI hides a native view whenever its element is not painted, so
        /// the page needs no explicit visibility handling.
        pub fn set_visible(&self, _visible: bool) {}

        pub fn evaluate_script(&self, script: &str) {
            let script = ns_string(script);
            // SAFETY: The web view is live and this runs on the main thread.
            // The completion handler is an Objective-C block and may be empty.
            let completion = RcBlock::new(|_: *mut AnyObject, _: *mut AnyObject| {});
            unsafe {
                let _: () = msg_send![
                    &*self.web_view,
                    evaluateJavaScript: &*script,
                    completionHandler: &*completion
                ];
            }
        }
    }

    unsafe fn create_webview(
        script: Option<&str>,
        messages: async_channel::Sender<String>,
    ) -> Retained<AnyObject> {
        let configuration: Retained<AnyObject> =
            unsafe { msg_send![class!(WKWebViewConfiguration), new] };
        let controller: Retained<AnyObject> =
            unsafe { msg_send![&*configuration, userContentController] };
        if let Some(script) = script {
            let source = ns_string(script);
            let script: Allocated<AnyObject> = unsafe { msg_send![class!(WKUserScript), alloc] };
            const AT_DOCUMENT_END: isize = 1;
            let script: Retained<AnyObject> = unsafe {
                msg_send![
                    script,
                    initWithSource: &*source,
                    injectionTime: AT_DOCUMENT_END,
                    forMainFrameOnly: true
                ]
            };
            unsafe {
                let _: () = msg_send![&*controller, addUserScript: &*script];
            }
        }
        let handler = script_message_handler(messages);
        unsafe {
            let _: () = msg_send![
                &*controller,
                addScriptMessageHandler: &*handler,
                name: &*ns_string("openliterature")
            ];
        }
        let allocated: Allocated<AnyObject> = unsafe { msg_send![class!(WKWebView), alloc] };
        unsafe {
            msg_send![
                allocated,
                initWithFrame: NSRect::ZERO,
                configuration: &*configuration
            ]
        }
    }

    fn ns_string(text: &str) -> Retained<AnyObject> {
        let text = CString::new(text).expect("web view strings contain no nul bytes");
        // SAFETY: The string is NUL-terminated and lives through the call.
        unsafe { msg_send![class!(NSString), stringWithUTF8String: text.as_ptr()] }
    }

    const SENDER: &CStr = c"sender";

    extern "C" fn received_message(
        this: &AnyObject,
        _: Sel,
        _controller: *mut AnyObject,
        message: *mut AnyObject,
    ) {
        // SAFETY: WebKit passes a live WKScriptMessage and the ivar holds the
        // sender installed for this handler. The script only posts strings.
        unsafe {
            let Some(ivar) = this.class().instance_variable(SENDER) else {
                return;
            };
            let sender = ivar.load::<*mut c_void>(this);
            if sender.is_null() {
                return;
            }
            let sender = &*(sender.cast::<async_channel::Sender<String>>());
            let body: *mut AnyObject = msg_send![message, body];
            let text: *const c_char = msg_send![body, UTF8String];
            if !text.is_null() {
                let text = CStr::from_ptr(text).to_string_lossy().into_owned();
                let _ = sender.try_send(text);
            }
        }
    }

    fn handler_class() -> &'static AnyClass {
        static CLASS: OnceLock<&'static AnyClass> = OnceLock::new();
        CLASS.get_or_init(|| {
            let mut builder = ClassBuilder::new(c"OpenLiteratureWebPageHandler", class!(NSObject))
                .expect("the web page handler class is only registered here");
            builder.add_ivar::<*mut c_void>(SENDER);
            // SAFETY: The function matches the signature of
            // `-userContentController:didReceiveScriptMessage:`.
            unsafe {
                builder.add_method(
                    sel!(userContentController:didReceiveScriptMessage:),
                    received_message as extern "C" fn(_, _, _, _),
                );
            }
            builder.register()
        })
    }

    fn script_message_handler(messages: async_channel::Sender<String>) -> Retained<AnyObject> {
        // The handler lives for as long as the web view. The sender is boxed so
        // that its address stays stable while WebKit holds the object.
        let sender = Box::into_raw(Box::new(messages)).cast::<c_void>();
        // SAFETY: The class was built from NSObject, and the ivar holds the
        // sender pointer written below.
        unsafe {
            let handler: Allocated<AnyObject> = msg_send![handler_class(), alloc];
            let handler: Retained<AnyObject> = msg_send![handler, init];
            if let Some(ivar) = handler_class().instance_variable(SENDER) {
                ivar.load_ptr::<*mut c_void>(&handler).write(sender);
            }
            handler
        }
    }
}

#[cfg(target_os = "windows")]
mod platform {
    use super::*;
    use anyhow::Result;
    use gpui::{AnyElement, App, Bounds, Pixels, Styled as _, Window};
    use std::cell::Cell;
    use std::rc::Rc;

    pub const SUPPORTED: bool = true;

    pub struct EmbeddedPage {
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

    impl EmbeddedPage {
        pub fn new(
            window: &mut Window,
            _cx: &mut App,
            url: &str,
            script: Option<&str>,
            messages: async_channel::Sender<String>,
        ) -> Result<Self> {
            let mut builder = wry::WebViewBuilder::new()
                .with_url(url)
                .with_visible(false)
                .with_focused(false);
            if let Some(script) = script {
                builder = builder.with_initialization_script(script);
            }
            let webview = builder
                .with_ipc_handler(move |request| {
                    let _ = messages.try_send(request.body().clone());
                })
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

        pub fn evaluate_script(&self, script: &str) {
            let _ = self.inner.webview.evaluate_script(script);
        }
    }
}

#[cfg(not(any(target_os = "macos", target_os = "windows")))]
mod platform {
    use super::*;
    use anyhow::{Result, anyhow};
    use gpui::{AnyElement, App, Window};

    pub const SUPPORTED: bool = false;

    pub struct EmbeddedPage;

    impl EmbeddedPage {
        pub fn new(
            _window: &mut Window,
            _cx: &mut App,
            _url: &str,
            _script: Option<&str>,
            _messages: async_channel::Sender<String>,
        ) -> Result<Self> {
            Err(anyhow!(
                "embedded web pages are not supported on this platform"
            ))
        }

        pub fn element(&self, _visible: bool) -> AnyElement {
            gpui::div().into_any_element()
        }

        pub fn set_visible(&self, _visible: bool) {}

        pub fn evaluate_script(&self, _script: &str) {}
    }
}
