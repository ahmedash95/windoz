//! A native view showing windoz's app icon that can be dragged into System Settings →
//! Privacy & Security → Accessibility (the list accepts dropped app bundles). It's laid over a
//! GPUI window, since GPUI can't start drags to other apps. Main thread only.

use std::ffi::c_void;
use std::path::{Path, PathBuf};

use objc2::rc::Retained;
use objc2::runtime::{AnyObject, ProtocolObject};
use objc2::{
    define_class, msg_send, AllocAnyThread, DefinedClass, MainThreadMarker, MainThreadOnly,
};
use objc2_app_kit::{
    NSCursor, NSDragOperation, NSDraggingContext, NSDraggingItem, NSDraggingSession,
    NSDraggingSource, NSEvent, NSImage, NSView, NSWorkspace,
};
use objc2_foundation::{NSArray, NSObjectProtocol, NSPoint, NSRect, NSSize, NSString, NSURL};
use windoz_types::Rect;

pub struct IconIvars {
    url: Retained<NSURL>,
    image: Retained<NSImage>,
}

define_class!(
    // SAFETY: NSView subclass without Drop; all methods run on the main thread.
    #[unsafe(super(NSView, objc2_app_kit::NSResponder, objc2::runtime::NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "WindozAppIconDragView"]
    #[ivars = IconIvars]
    pub struct AppIconDragView;

    unsafe impl NSObjectProtocol for AppIconDragView {}

    unsafe impl NSDraggingSource for AppIconDragView {
        #[unsafe(method(draggingSession:sourceOperationMaskForDraggingContext:))]
        fn source_operation_mask(
            &self,
            _session: &NSDraggingSession,
            _context: NSDraggingContext,
        ) -> NSDragOperation {
            NSDragOperation::Copy | NSDragOperation::Link | NSDragOperation::Generic
        }
    }

    impl AppIconDragView {
        #[unsafe(method(drawRect:))]
        fn draw_rect(&self, _dirty: NSRect) {
            self.ivars().image.drawInRect(self.bounds());
        }

        #[unsafe(method(mouseDown:))]
        fn mouse_down(&self, event: &NSEvent) {
            let url = &self.ivars().url;
            let writer = ProtocolObject::from_ref(&**url);
            let item = NSDraggingItem::initWithPasteboardWriter(NSDraggingItem::alloc(), writer);
            let image: &AnyObject = self.ivars().image.as_ref();
            // SAFETY: contents is an NSImage, which is what dragging frames accept.
            unsafe { item.setDraggingFrame_contents(self.bounds(), Some(image)) };
            let items = NSArray::from_retained_slice(&[item]);
            self.beginDraggingSessionWithItems_event_source(&items, event, ProtocolObject::from_ref(self));
        }

        #[unsafe(method(mouseDownCanMoveWindow))]
        fn mouse_down_can_move_window(&self) -> bool {
            false
        }

        #[unsafe(method(acceptsFirstMouse:))]
        fn accepts_first_mouse(&self, _event: Option<&NSEvent>) -> bool {
            true
        }

        #[unsafe(method(resetCursorRects))]
        fn reset_cursor_rects(&self) {
            self.addCursorRect_cursor(self.bounds(), &NSCursor::openHandCursor());
        }
    }
);

/// The bundle to drag: the running `.app`, or the executable itself outside a bundle (dev runs).
pub fn app_bundle_path() -> PathBuf {
    let exe = std::env::current_exe().unwrap_or_default();
    exe.ancestors()
        .find(|p| p.extension().is_some_and(|e| e == "app"))
        .map(Path::to_path_buf)
        .unwrap_or(exe)
}

/// Handle to the overlay view; drop it to leave the view in place until its window closes.
pub struct AppIconDrag {
    view: Retained<AppIconDragView>,
}

impl AppIconDrag {
    /// Add the icon view to the window whose content view is `ns_view` (GPUI's
    /// `AppKitWindowHandle::ns_view`). Returns `None` off the main thread.
    pub fn attach(ns_view: *mut c_void) -> Option<AppIconDrag> {
        let mtm = MainThreadMarker::new()?;
        if ns_view.is_null() {
            return None;
        }
        // SAFETY: caller passes GPUI's live NSView for a window on this (main) thread.
        let parent: &NSView = unsafe { &*ns_view.cast::<NSView>() };
        let path = app_bundle_path();
        let ns_path = NSString::from_str(&path.to_string_lossy());
        let url = NSURL::fileURLWithPath(&ns_path);
        let image = NSWorkspace::sharedWorkspace().iconForFile(&ns_path);
        let this = AppIconDragView::alloc(mtm).set_ivars(IconIvars { url, image });
        let zero = NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(0.0, 0.0));
        // SAFETY: NSView's designated initializer.
        let view: Retained<AppIconDragView> =
            unsafe { msg_send![super(this), initWithFrame: zero] };
        parent.addSubview(&view);
        Some(AppIconDrag { view })
    }

    /// Place the view at `frame`, given in the parent's top-left-origin coordinates (GPUI's).
    pub fn set_frame(&self, frame: Rect) {
        let Some(parent) = (unsafe { self.view.superview() }) else {
            return;
        };
        let y = if parent.isFlipped() {
            frame.y
        } else {
            parent.bounds().size.height - frame.y - frame.height
        };
        let rect = NSRect::new(
            NSPoint::new(frame.x, y),
            NSSize::new(frame.width, frame.height),
        );
        if self.view.frame() != rect {
            self.view.setFrame(rect);
            if let Some(w) = self.view.window() {
                w.invalidateCursorRectsForView(&self.view);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bundle_path_falls_back_to_the_executable_outside_an_app() {
        let p = app_bundle_path();
        assert!(p.extension().is_some_and(|e| e == "app") || p == std::env::current_exe().unwrap());
    }
}
