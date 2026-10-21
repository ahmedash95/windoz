//! NSStatusItem + NSMenu with an objc2-defined action target. Main thread only.

use objc2::rc::Retained;
use objc2::runtime::NSObject;
use objc2::{define_class, msg_send, sel, DefinedClass, MainThreadMarker, MainThreadOnly};
use objc2_app_kit::{NSMenu, NSMenuItem, NSStatusBar, NSStatusItem, NSVariableStatusItemLength};
use objc2_foundation::{ns_string, NSObjectProtocol, NSString};

use crate::status_item::MenuAction;

pub struct TargetIvars {
    on_action: Box<dyn Fn(MenuAction) + 'static>,
}

const TAGS: &[(isize, MenuAction)] = &[
    (1, MenuAction::ToggleEnabled),
    (2, MenuAction::ReloadConfig),
    (3, MenuAction::OpenConfig),
    (4, MenuAction::OpenLogs),
    (5, MenuAction::ShowDebugWindows),
    (6, MenuAction::Quit),
];

fn action_for_tag(tag: isize) -> Option<MenuAction> {
    TAGS.iter().find(|(t, _)| *t == tag).map(|(_, a)| *a)
}

define_class!(
    // SAFETY: NSObject has no subclassing requirements; we don't implement Drop.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "WindozStatusMenuTarget"]
    #[ivars = TargetIvars]
    pub struct MenuTarget;

    unsafe impl NSObjectProtocol for MenuTarget {}

    impl MenuTarget {
        #[unsafe(method(menuAction:))]
        fn menu_action(&self, sender: &NSMenuItem) {
            let tag = sender.tag();
            match action_for_tag(tag) {
                Some(a) => {
                    let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                        (self.ivars().on_action)(a)
                    }));
                    if r.is_err() {
                        tracing::error!("panic in status menu action handler");
                    }
                }
                None => tracing::warn!(tag, "unknown status menu tag"),
            }
        }
    }
);

impl MenuTarget {
    fn new(mtm: MainThreadMarker, on_action: Box<dyn Fn(MenuAction) + 'static>) -> Retained<Self> {
        let this = Self::alloc(mtm).set_ivars(TargetIvars { on_action });
        // SAFETY: NSObject's designated initializer.
        unsafe { msg_send![super(this), init] }
    }
}

pub struct Inner {
    mtm: MainThreadMarker,
    item: Retained<NSStatusItem>,
    toggle: Retained<NSMenuItem>,
    menu: Retained<NSMenu>,
    _target: Retained<MenuTarget>,
}

fn toggle_label(enabled: bool) -> &'static NSString {
    if enabled {
        ns_string!("Disable")
    } else {
        ns_string!("Enable")
    }
}

impl Inner {
    pub fn new(mtm: MainThreadMarker, on_action: Box<dyn Fn(MenuAction) + 'static>) -> Inner {
        let target = MenuTarget::new(mtm, on_action);
        let menu = NSMenu::new(mtm);
        let make = |title: &NSString, tag: isize| -> Retained<NSMenuItem> {
            // SAFETY: valid selector implemented by MenuTarget.
            let item = unsafe {
                NSMenuItem::initWithTitle_action_keyEquivalent(
                    NSMenuItem::alloc(mtm),
                    title,
                    Some(sel!(menuAction:)),
                    ns_string!(""),
                )
            };
            // SAFETY: target outlives the menu (both held by Inner).
            unsafe { item.setTarget(Some(&target)) };
            item.setTag(tag);
            item
        };
        let toggle = make(toggle_label(true), 1);
        menu.addItem(&toggle);
        menu.addItem(&NSMenuItem::separatorItem(mtm));
        menu.addItem(&make(ns_string!("Reload config"), 2));
        menu.addItem(&make(ns_string!("Open config"), 3));
        menu.addItem(&make(ns_string!("Open logs"), 4));
        menu.addItem(&make(ns_string!("Debug windows"), 5));
        menu.addItem(&NSMenuItem::separatorItem(mtm));
        menu.addItem(&make(ns_string!("Quit windoz"), 6));

        let item = NSStatusBar::systemStatusBar().statusItemWithLength(NSVariableStatusItemLength);
        item.setMenu(Some(&menu));
        if let Some(button) = item.button(mtm) {
            button.setTitle(ns_string!("windoz"));
        }
        Inner {
            mtm,
            item,
            toggle,
            menu,
            _target: target,
        }
    }

    pub fn set_status(&self, title: &str, enabled: bool) {
        if let Some(button) = self.item.button(self.mtm) {
            button.setTitle(&NSString::from_str(title));
        }
        self.toggle.setTitle(toggle_label(enabled));
    }
}

impl Inner {
    /// Fire the menu item at `index` as if clicked (tests/examples).
    pub fn perform_item(&self, index: isize) {
        self.menu.performActionForItemAtIndex(index);
    }
}

impl Drop for Inner {
    fn drop(&mut self) {
        NSStatusBar::systemStatusBar().removeStatusItem(&self.item);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tags_round_trip() {
        for (tag, action) in TAGS {
            assert_eq!(action_for_tag(*tag), Some(*action));
        }
        assert_eq!(action_for_tag(99), None);
    }
}
