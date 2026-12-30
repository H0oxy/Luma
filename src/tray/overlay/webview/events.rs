//! All callbacks run on the tray STA. They enqueue owned values and return
//! before the message pump touches any window. Dropping the receiver retires
//! a generation, including a controller that completes after a rapid hide.
use super::{WAKE, abi::*};
use std::sync::mpsc::Sender;
use windows_core::{HRESULT, IUnknown, IUnknown_Vtbl, Interface, implement, interface};
use windows_sys::Win32::{Foundation::HWND, UI::WindowsAndMessaging::PostMessageW};

pub(super) enum Event {
    Environment(Environment3),
    Created(Controller2),
    Displayed(u64),
    Failed(HRESULT),
}

#[derive(Clone)]
pub(super) struct Mailbox {
    pub tray: HWND,
    pub url: String,
    pub tx: Sender<Event>,
}

impl Mailbox {
    fn send(&self, result: windows_core::Result<Event>) {
        let event = result.unwrap_or_else(|e| Event::Failed(e.code()));
        if self.tx.send(event).is_ok() {
            unsafe {
                PostMessageW(self.tray, WAKE, 0, 0);
            }
        }
    }
}

fn borrow<T: Interface>(raw: Raw) -> windows_core::Result<T> {
    let unknown = unsafe { IUnknown::from_raw_borrowed(&raw) }
        .ok_or_else(|| windows_core::Error::from_hresult(HRESULT(0x80004003u32 as i32)))?;
    unknown.cast()
}

// WebView2 owns an AddRef to each callback. These are apartment-bound
// objects and expose neither host commands nor arbitrary script execution.
#[interface("4e8a3389-c9d8-4bd2-b6b5-124fee6cc14d")]
pub(super) unsafe trait EnvironmentReady: IUnknown {
    fn invoke(&self, code: HRESULT, object: Raw) -> HRESULT;
}
#[interface("02fab84b-1428-4fb7-ad45-1b2e64736184")]
pub(super) unsafe trait ControllerReady: IUnknown {
    fn invoke(&self, code: HRESULT, object: Raw) -> HRESULT;
}
#[interface("57213f19-00e6-49fa-8e07-898ea01ecbd2")]
unsafe trait Received: IUnknown {
    fn invoke(&self, sender: Raw, args: Raw) -> HRESULT;
}
#[interface("9adbe429-f36d-432b-9ddc-f8881fbd76e3")]
unsafe trait Starting: IUnknown {
    fn invoke(&self, sender: Raw, args: Raw) -> HRESULT;
}
#[interface("d4c185fe-c81c-4989-97af-2d3fa7ab5651")]
unsafe trait Requested: IUnknown {
    fn invoke(&self, sender: Raw, args: Raw) -> HRESULT;
}
#[interface("79e0aea4-990b-42d9-aa1d-0fcc2e5bc7f1")]
unsafe trait Failure: IUnknown {
    fn invoke(&self, sender: Raw, args: Raw) -> HRESULT;
}

#[implement(
    EnvironmentReady,
    ControllerReady,
    Received,
    Starting,
    Requested,
    Failure,
    Agile = false
)]
pub(super) struct Callbacks(pub Mailbox);

impl EnvironmentReady_Impl for Callbacks_Impl {
    unsafe fn invoke(&self, code: HRESULT, object: Raw) -> HRESULT {
        self.0.send(
            code.ok()
                .and_then(|_| borrow(object))
                .map(Event::Environment),
        );
        HRESULT(0)
    }
}
impl ControllerReady_Impl for Callbacks_Impl {
    unsafe fn invoke(&self, code: HRESULT, object: Raw) -> HRESULT {
        self.0
            .send(code.ok().and_then(|_| borrow(object)).map(Event::Created));
        HRESULT(0)
    }
}

impl Starting_Impl for Callbacks_Impl {
    unsafe fn invoke(&self, _: Raw, args: Raw) -> HRESULT {
        let Ok(nav) = borrow::<Navigation>(args) else {
            return HRESULT(-1);
        };
        let uri = super::string(|p| unsafe { (nav.vtable().uri)(nav.as_raw(), p) });
        if uri.as_deref() != Some(self.0.url.as_str()) {
            return unsafe { (nav.vtable().cancel)(nav.as_raw(), 1) };
        }
        HRESULT(0)
    }
}
impl Requested_Impl for Callbacks_Impl {
    unsafe fn invoke(&self, _: Raw, args: Raw) -> HRESULT {
        let Ok(popup) = borrow::<Popup>(args) else {
            return HRESULT(-1);
        };
        unsafe { (popup.vtable().handled)(popup.as_raw(), 1) }
    }
}
impl Received_Impl for Callbacks_Impl {
    unsafe fn invoke(&self, _: Raw, args: Raw) -> HRESULT {
        let Ok(msg) = borrow::<Message>(args) else {
            return HRESULT(-1);
        };
        let source = super::string(|p| unsafe { (msg.vtable().source)(msg.as_raw(), p) });
        if source.as_deref() == Some(self.0.url.as_str())
            && let Some(s) = super::string(|p| unsafe { (msg.vtable().string)(msg.as_raw(), p) })
            && let Ok(eid) = s.parse::<u64>()
        {
            self.0.send(Ok(Event::Displayed(eid)));
        }
        HRESULT(0)
    }
}
impl Failure_Impl for Callbacks_Impl {
    unsafe fn invoke(&self, _: Raw, _: Raw) -> HRESULT {
        self.0
            .send(Ok(Event::Failed(HRESULT(0x80004005u32 as i32))));
        HRESULT(0)
    }
}

pub(super) fn listen(view: &Browser, mailbox: &Mailbox) -> windows_core::Result<()> {
    let start: Starting = Callbacks(mailbox.clone()).into();
    let popup = start.cast::<Requested>()?;
    let failed = start.cast::<Failure>()?;
    let received = start.cast::<Received>()?;
    let mut token = 0;
    unsafe {
        let v = view.vtable();
        for (add, listener) in [
            (v.navigation_starting, start.as_raw()),
            (v.new_window, popup.as_raw()),
            (v.process_failed, failed.as_raw()),
            (v.web_message, received.as_raw()),
        ] {
            add(view.as_raw(), listener, &mut token).ok()?;
        }
    }
    Ok(())
}
