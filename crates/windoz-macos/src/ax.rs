//! Thin, error-tolerant wrappers around AXUIElement. Every call returns a `Result`; nothing here
//! panics. Elements are not `Send` and must stay on the thread that created them.

use std::ffi::c_void;
use std::ptr::NonNull;

use objc2_application_services::{AXError, AXUIElement, AXValue, AXValueType};
use objc2_core_foundation::{CFArray, CFBoolean, CFRetained, CFString, CFType, CGPoint, CGSize};
use windoz_types::{Point, Rect, WindowId};

use crate::ffi;

/// AX attribute / action / notification names. The C headers define these as `CFSTR` macros,
/// so the bindings don't export them.
pub mod names {
    pub const WINDOWS: &str = "AXWindows";
    pub const FOCUSED_WINDOW: &str = "AXFocusedWindow";
    pub const ROLE: &str = "AXRole";
    pub const SUBROLE: &str = "AXSubrole";
    pub const TITLE: &str = "AXTitle";
    pub const IDENTIFIER: &str = "AXIdentifier";
    pub const FOCUSED: &str = "AXFocused";
    pub const MAIN: &str = "AXMain";
    pub const MINIMIZED: &str = "AXMinimized";
    pub const FULLSCREEN: &str = "AXFullScreen";
    pub const POSITION: &str = "AXPosition";
    pub const SIZE: &str = "AXSize";
    pub const ENABLED: &str = "AXEnabled";
    pub const CLOSE_BUTTON: &str = "AXCloseButton";
    pub const FULLSCREEN_BUTTON: &str = "AXFullScreenButton";
    pub const ZOOM_BUTTON: &str = "AXZoomButton";
    pub const MINIMIZE_BUTTON: &str = "AXMinimizeButton";
    pub const ENHANCED_USER_INTERFACE: &str = "AXEnhancedUserInterface";

    pub const RAISE: &str = "AXRaise";
    pub const PRESS: &str = "AXPress";

    pub const WINDOW_CREATED: &str = "AXWindowCreated";
    pub const FOCUSED_WINDOW_CHANGED: &str = "AXFocusedWindowChanged";
    pub const MAIN_WINDOW_CHANGED: &str = "AXMainWindowChanged";
    pub const APPLICATION_HIDDEN: &str = "AXApplicationHidden";
    pub const APPLICATION_SHOWN: &str = "AXApplicationShown";
    pub const UI_ELEMENT_DESTROYED: &str = "AXUIElementDestroyed";
    pub const MOVED: &str = "AXMoved";
    pub const RESIZED: &str = "AXResized";
    pub const MINIATURIZED: &str = "AXWindowMiniaturized";
    pub const DEMINIATURIZED: &str = "AXWindowDeminiaturized";
    pub const TITLE_CHANGED: &str = "AXTitleChanged";
}

/// AX failure, collapsed to what callers care about.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AxErr {
    /// Element is gone (window closed, app quit).
    InvalidElement,
    /// App didn't answer in time or is busy (`kAXErrorCannotComplete`).
    CannotComplete,
    Unsupported,
    ApiDisabled,
    Other(i32),
}

impl AxErr {
    pub fn from_code(e: AXError) -> AxErr {
        match e {
            AXError::InvalidUIElement | AXError::InvalidUIElementObserver => AxErr::InvalidElement,
            AXError::CannotComplete => AxErr::CannotComplete,
            AXError::AttributeUnsupported
            | AXError::ActionUnsupported
            | AXError::NotificationUnsupported
            | AXError::NotImplemented
            | AXError::ParameterizedAttributeUnsupported => AxErr::Unsupported,
            AXError::APIDisabled => AxErr::ApiDisabled,
            other => AxErr::Other(other.0),
        }
    }
}

pub type AxResult<T> = Result<T, AxErr>;

fn check(e: AXError) -> AxResult<()> {
    if e == AXError::Success {
        Ok(())
    } else {
        Err(AxErr::from_code(e))
    }
}

/// Views an untyped CFArray as an array of CFTypes (every CF array element is a CFType).
pub fn cf_array_of_types(arr: CFRetained<CFArray>) -> CFRetained<CFArray<CFType>> {
    // SAFETY: CFArrays returned by AX / CG APIs hold CF objects.
    unsafe { CFRetained::cast_unchecked(arr) }
}

pub fn cfstr(s: &str) -> CFRetained<CFString> {
    CFString::from_str(s)
}

/// Owned AXUIElement.
#[derive(Clone)]
pub struct AxElement(pub CFRetained<AXUIElement>);

impl std::fmt::Debug for AxElement {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "AxElement({:p})", CFRetained::as_ptr(&self.0))
    }
}

impl AxElement {
    pub fn application(pid: i32) -> AxElement {
        // SAFETY: AXUIElementCreateApplication accepts any pid; invalid pids yield an element
        // whose calls fail with InvalidUIElement.
        AxElement(unsafe { AXUIElement::new_application(pid) })
    }

    pub fn system_wide() -> AxElement {
        // SAFETY: no preconditions.
        AxElement(unsafe { AXUIElement::new_system_wide() })
    }

    /// Wraps a borrowed element pointer from an AX callback, retaining it.
    ///
    /// # Safety
    /// `ptr` must point to a live AXUIElement.
    pub unsafe fn from_borrowed(ptr: NonNull<AXUIElement>) -> AxElement {
        AxElement(unsafe { CFRetained::retain(ptr) })
    }

    pub fn as_ref(&self) -> &AXUIElement {
        &self.0
    }

    /// Same AX element (`CFEqual`).
    pub fn is_same(&self, other: &AxElement) -> bool {
        *self.0 == *other.0
    }

    pub fn set_messaging_timeout(&self, seconds: f32) {
        // SAFETY: valid element; failure is harmless.
        let e = unsafe { self.0.set_messaging_timeout(seconds) };
        if e != AXError::Success {
            tracing::debug!(err = e.0, "AXUIElementSetMessagingTimeout failed");
        }
    }

    /// CGWindowID of this window element via the private `_AXUIElementGetWindow`.
    pub fn window_id(&self) -> AxResult<WindowId> {
        let mut id: u32 = 0;
        let ptr = CFRetained::as_ptr(&self.0).as_ptr() as *const c_void;
        // SAFETY: element pointer is valid for the duration of the call.
        let e = unsafe { ffi::_AXUIElementGetWindow(ptr, &mut id) };
        check(AXError(e))?;
        if id == 0 {
            return Err(AxErr::InvalidElement);
        }
        Ok(id)
    }

    /// Raw attribute value. Missing values (`kAXErrorNoValue`, unsupported attribute) are
    /// `Ok(None)`.
    pub fn attr(&self, name: &str) -> AxResult<Option<CFRetained<CFType>>> {
        let key = cfstr(name);
        let mut out: *const CFType = std::ptr::null();
        // SAFETY: out pointer is valid; on success we own a +1 reference.
        let e = unsafe { self.0.copy_attribute_value(&key, NonNull::from(&mut out)) };
        match e {
            AXError::Success => match NonNull::new(out as *mut CFType) {
                // SAFETY: Copy rule, +1 retained.
                Some(p) => Ok(Some(unsafe { CFRetained::from_raw(p) })),
                None => Ok(None),
            },
            AXError::NoValue | AXError::AttributeUnsupported => Ok(None),
            other => Err(AxErr::from_code(other)),
        }
    }

    pub fn string(&self, name: &str) -> AxResult<Option<String>> {
        Ok(self
            .attr(name)?
            .and_then(|v| v.downcast::<CFString>().ok())
            .map(|s| s.to_string()))
    }

    pub fn bool(&self, name: &str) -> AxResult<Option<bool>> {
        let Some(v) = self.attr(name)? else {
            return Ok(None);
        };
        if let Some(b) = v.downcast_ref::<CFBoolean>() {
            return Ok(Some(b.as_bool()));
        }
        if let Some(n) = v.downcast_ref::<objc2_core_foundation::CFNumber>() {
            return Ok(n.as_i64().map(|n| n != 0));
        }
        Ok(None)
    }

    pub fn element(&self, name: &str) -> AxResult<Option<AxElement>> {
        Ok(self
            .attr(name)?
            .and_then(|v| v.downcast::<AXUIElement>().ok())
            .map(AxElement))
    }

    pub fn elements(&self, name: &str) -> AxResult<Vec<AxElement>> {
        let Some(v) = self.attr(name)? else {
            return Ok(Vec::new());
        };
        let Ok(arr) = v.downcast::<CFArray>() else {
            return Ok(Vec::new());
        };
        let arr = cf_array_of_types(arr);
        let mut out = Vec::with_capacity(arr.len());
        for i in 0..arr.len() {
            if let Some(item) = arr.get(i) {
                if let Ok(el) = item.downcast::<AXUIElement>() {
                    out.push(AxElement(el));
                }
            }
        }
        Ok(out)
    }

    fn ax_value<T: Default>(&self, name: &str, ty: AXValueType) -> AxResult<Option<T>> {
        let Some(v) = self.attr(name)? else {
            return Ok(None);
        };
        let Ok(val) = v.downcast::<AXValue>() else {
            return Ok(None);
        };
        let mut out = T::default();
        // SAFETY: `out` has the layout of the requested AXValueType.
        let ok = unsafe {
            val.r#type() == ty && val.value(ty, NonNull::from(&mut out).cast::<c_void>())
        };
        Ok(ok.then_some(out))
    }

    pub fn position(&self) -> AxResult<Option<Point>> {
        Ok(self
            .ax_value::<CGPoint>(names::POSITION, AXValueType::CGPoint)?
            .map(|p| Point { x: p.x, y: p.y }))
    }

    pub fn size(&self) -> AxResult<Option<CGSize>> {
        self.ax_value::<CGSize>(names::SIZE, AXValueType::CGSize)
    }

    pub fn frame(&self) -> AxResult<Option<Rect>> {
        let Some(p) = self.position()? else {
            return Ok(None);
        };
        let Some(s) = self.size()? else {
            return Ok(None);
        };
        Ok(Some(Rect::new(p.x, p.y, s.width, s.height)))
    }

    pub fn set(&self, name: &str, value: &CFType) -> AxResult<()> {
        let key = cfstr(name);
        // SAFETY: valid element / key / value.
        check(unsafe { self.0.set_attribute_value(&key, value) })
    }

    pub fn set_bool(&self, name: &str, value: bool) -> AxResult<()> {
        self.set(name, CFBoolean::new(value))
    }

    pub fn set_position(&self, p: Point) -> AxResult<()> {
        let mut pt = CGPoint { x: p.x, y: p.y };
        // SAFETY: pointer to a CGPoint matches AXValueType::CGPoint.
        let v = unsafe { AXValue::new(AXValueType::CGPoint, NonNull::from(&mut pt).cast()) }
            .ok_or(AxErr::Other(-1))?;
        self.set(names::POSITION, &v)
    }

    pub fn set_size(&self, width: f64, height: f64) -> AxResult<()> {
        let mut sz = CGSize { width, height };
        // SAFETY: pointer to a CGSize matches AXValueType::CGSize.
        let v = unsafe { AXValue::new(AXValueType::CGSize, NonNull::from(&mut sz).cast()) }
            .ok_or(AxErr::Other(-1))?;
        self.set(names::SIZE, &v)
    }

    pub fn perform(&self, action: &str) -> AxResult<()> {
        let a = cfstr(action);
        // SAFETY: valid element / action.
        check(unsafe { self.0.perform_action(&a) })
    }

    pub fn attribute_names(&self) -> AxResult<Vec<String>> {
        let mut out: *const CFArray = std::ptr::null();
        // SAFETY: out pointer valid; Copy rule.
        check(unsafe { self.0.copy_attribute_names(NonNull::from(&mut out)) })?;
        let Some(p) = NonNull::new(out as *mut CFArray) else {
            return Ok(Vec::new());
        };
        // SAFETY: +1 retained array of CFStrings.
        let arr = cf_array_of_types(unsafe { CFRetained::from_raw(p) });
        let mut names = Vec::new();
        for i in 0..arr.len() {
            if let Some(item) = arr.get(i) {
                if let Ok(s) = item.downcast::<CFString>() {
                    names.push(s.to_string());
                }
            }
        }
        Ok(names)
    }
}

/// Short description of an arbitrary CF value for debug dumps.
pub fn describe_value(v: &CFType) -> String {
    if let Some(s) = v.downcast_ref::<CFString>() {
        return format!("{:?}", s.to_string());
    }
    if let Some(b) = v.downcast_ref::<CFBoolean>() {
        return b.as_bool().to_string();
    }
    if let Some(n) = v.downcast_ref::<objc2_core_foundation::CFNumber>() {
        return n
            .as_f64()
            .map(|f| f.to_string())
            .unwrap_or_else(|| "<number>".into());
    }
    if let Some(a) = v.downcast_ref::<CFArray>() {
        return format!("<array of {}>", a.len());
    }
    if let Some(e) = v.downcast_ref::<AXUIElement>() {
        let el = AxElement(objc2_core_foundation::Type::retain(e));
        let role = el.string(names::ROLE).ok().flatten().unwrap_or_default();
        let sub = el.string(names::SUBROLE).ok().flatten().unwrap_or_default();
        let en = el
            .bool(names::ENABLED)
            .ok()
            .flatten()
            .map(|b| format!(" enabled={b}"))
            .unwrap_or_default();
        return format!("<element {role}/{sub}{en}>");
    }
    if let Some(val) = v.downcast_ref::<AXValue>() {
        // SAFETY: reading the type tag of a valid AXValue.
        let ty = unsafe { val.r#type() };
        let mut buf = [0f64; 4];
        // SAFETY: buffer is large enough for any CG geometry type.
        let ok = unsafe { val.value(ty, NonNull::from(&mut buf).cast()) };
        if ok {
            return match ty {
                AXValueType::CGPoint => format!("({}, {})", buf[0], buf[1]),
                AXValueType::CGSize => format!("{}x{}", buf[0], buf[1]),
                AXValueType::CGRect => {
                    format!("({}, {}) {}x{}", buf[0], buf[1], buf[2], buf[3])
                }
                _ => "<axvalue>".into(),
            };
        }
        return "<axvalue>".into();
    }
    "<value>".into()
}
