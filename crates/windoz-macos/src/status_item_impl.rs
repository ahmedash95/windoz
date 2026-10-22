//! NSStatusItem + NSMenu with an objc2-defined action target. Main thread only.

use std::cell::RefCell;

use objc2::rc::Retained;
use objc2::runtime::{AnyObject, NSObject, ProtocolObject};
use objc2::{
    define_class, msg_send, sel, AllocAnyThread, DefinedClass, MainThreadMarker, MainThreadOnly,
};
use objc2_app_kit::{
    NSColor, NSControlStateValueOff, NSControlStateValueOn, NSFont, NSFontAttributeName,
    NSFontWeightRegular, NSForegroundColorAttributeName, NSMenu, NSMenuDelegate, NSMenuItem,
    NSStatusBar, NSStatusItem, NSVariableStatusItemLength,
};
use objc2_foundation::{
    ns_string, NSAttributedString, NSAttributedStringKey, NSDictionary, NSMutableAttributedString,
    NSObjectProtocol, NSString,
};

use crate::status_item::{MenuAction, WorkspaceEntry};

pub struct TargetIvars {
    on_action: Box<dyn Fn(MenuAction) + 'static>,
    /// Workspace names behind the workspace menu items, indexed by `tag - WORKSPACE_TAG_BASE`.
    workspaces: RefCell<Vec<String>>,
    /// The "Launch at login" item; its checkmark is refreshed every time the menu opens.
    login_item: RefCell<Option<Retained<NSMenuItem>>>,
}

/// Tags at or above this are workspace items.
const WORKSPACE_TAG_BASE: isize = 1000;

const TAGS: &[(isize, MenuAction)] = &[
    (1, MenuAction::ToggleEnabled),
    (2, MenuAction::ReloadConfig),
    (3, MenuAction::OpenConfig),
    (4, MenuAction::OpenLogs),
    (5, MenuAction::ShowDebugWindows),
    (6, MenuAction::Quit),
    (7, MenuAction::ToggleLaunchAtLogin),
];

fn action_for_tag(tag: isize) -> Option<MenuAction> {
    TAGS.iter().find(|(t, _)| *t == tag).map(|(_, a)| a.clone())
}

define_class!(
    // SAFETY: NSObject has no subclassing requirements; we don't implement Drop.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "WindozStatusMenuTarget"]
    #[ivars = TargetIvars]
    pub struct MenuTarget;

    unsafe impl NSObjectProtocol for MenuTarget {}

    unsafe impl NSMenuDelegate for MenuTarget {
        #[unsafe(method(menuWillOpen:))]
        fn menu_will_open(&self, _menu: &NSMenu) {
            if let Some(item) = self.ivars().login_item.borrow().as_ref() {
                item.setState(on_off(crate::start_at_login_enabled()));
            }
        }
    }

    impl MenuTarget {
        #[unsafe(method(menuAction:))]
        fn menu_action(&self, sender: &NSMenuItem) {
            let tag = sender.tag();
            let action = if tag >= WORKSPACE_TAG_BASE {
                let i = (tag - WORKSPACE_TAG_BASE) as usize;
                self.ivars().workspaces.borrow().get(i).cloned().map(MenuAction::FocusWorkspace)
            } else {
                action_for_tag(tag)
            };
            match action {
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
        let this = Self::alloc(mtm).set_ivars(TargetIvars {
            on_action,
            workspaces: RefCell::new(Vec::new()),
            login_item: RefCell::new(None),
        });
        // SAFETY: NSObject's designated initializer.
        unsafe { msg_send![super(this), init] }
    }
}

/// Entries, mode and enabled flag last drawn.
type Shown = (Vec<WorkspaceEntry>, Option<String>, bool);

pub struct Inner {
    mtm: MainThreadMarker,
    item: Retained<NSStatusItem>,
    toggle: Retained<NSMenuItem>,
    menu: Retained<NSMenu>,
    target: Retained<MenuTarget>,
    /// Workspace items currently at the top of the menu, followed by `ws_separator`.
    ws_items: RefCell<Vec<Retained<NSMenuItem>>>,
    ws_separator: Retained<NSMenuItem>,
    /// Last entries shown, to skip redundant redraws.
    shown: RefCell<Option<Shown>>,
}

fn on_off(on: bool) -> objc2_app_kit::NSControlStateValue {
    if on {
        NSControlStateValueOn
    } else {
        NSControlStateValueOff
    }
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
        let ws_separator = NSMenuItem::separatorItem(mtm);
        ws_separator.setHidden(true);
        menu.addItem(&ws_separator);
        let toggle = make(toggle_label(true), 1);
        menu.addItem(&toggle);
        menu.addItem(&NSMenuItem::separatorItem(mtm));
        menu.addItem(&make(ns_string!("Reload config"), 2));
        menu.addItem(&make(ns_string!("Open config"), 3));
        menu.addItem(&make(ns_string!("Open logs"), 4));
        menu.addItem(&make(ns_string!("Debug windows"), 5));
        menu.addItem(&NSMenuItem::separatorItem(mtm));
        let login_item = make(ns_string!("Launch at login"), 7);
        login_item.setState(on_off(crate::start_at_login_enabled()));
        menu.addItem(&login_item);
        *target.ivars().login_item.borrow_mut() = Some(login_item);
        menu.addItem(&NSMenuItem::separatorItem(mtm));
        menu.addItem(&make(ns_string!("Quit windoz"), 6));
        menu.setDelegate(Some(ProtocolObject::from_ref(&*target)));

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
            target,
            ws_items: RefCell::new(Vec::new()),
            ws_separator,
            shown: RefCell::new(None),
        }
    }

    pub fn set_workspaces(&self, entries: &[WorkspaceEntry], mode: Option<&str>, enabled: bool) {
        let key = (entries.to_vec(), mode.map(str::to_string), enabled);
        if self.shown.borrow().as_ref() == Some(&key) {
            return;
        }
        *self.shown.borrow_mut() = Some(key);

        if let Some(button) = self.item.button(self.mtm) {
            button.setAttributedTitle(&title_for(entries, mode, enabled));
        }
        self.toggle.setTitle(toggle_label(enabled));
        self.rebuild_workspace_items(entries);
    }

    fn rebuild_workspace_items(&self, entries: &[WorkspaceEntry]) {
        let mut items = self.ws_items.borrow_mut();
        for old in items.drain(..) {
            self.menu.removeItem(&old);
        }
        *self.target.ivars().workspaces.borrow_mut() =
            entries.iter().map(|e| e.name.clone()).collect();
        for (i, e) in entries.iter().enumerate() {
            let title = NSString::from_str(&menu_label(e));
            // SAFETY: valid selector implemented by MenuTarget.
            let item = unsafe {
                NSMenuItem::initWithTitle_action_keyEquivalent(
                    NSMenuItem::alloc(self.mtm),
                    &title,
                    Some(sel!(menuAction:)),
                    ns_string!(""),
                )
            };
            // SAFETY: target outlives the menu (both held by Inner).
            unsafe { item.setTarget(Some(&self.target)) };
            item.setTag(WORKSPACE_TAG_BASE + i as isize);
            item.setState(on_off(e.focused));
            self.menu.insertItem_atIndex(&item, i as isize);
            items.push(item);
        }
        self.ws_separator.setHidden(entries.is_empty());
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

/// Menu entry for a workspace: just its name (`1`, `A`).
fn menu_label(e: &WorkspaceEntry) -> String {
    e.name.clone()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Style {
    /// The focused workspace
    Focused,
    /// Mode suffix / disabled marker
    Note,
}

/// Title runs: the focused workspace only (`1`, `A`), plus the mode outside the main mode and
/// `(off)` while disabled.
fn title_runs(
    entries: &[WorkspaceEntry],
    mode: Option<&str>,
    enabled: bool,
) -> Vec<(String, Style)> {
    let name = entries
        .iter()
        .find(|e| e.focused)
        .map_or_else(|| "windoz".to_string(), |e| e.name.clone());
    let mut runs = vec![(name, Style::Focused)];
    if let Some(m) = mode.filter(|m| !m.is_empty() && *m != "main") {
        runs.push((format!(" [{m}]"), Style::Note));
    }
    if !enabled {
        runs.push((" (off)".into(), Style::Note));
    }
    runs
}

fn title_for(
    entries: &[WorkspaceEntry],
    mode: Option<&str>,
    enabled: bool,
) -> Retained<NSAttributedString> {
    let out = NSMutableAttributedString::new();
    let size = NSFont::menuBarFontOfSize(0.0).pointSize();
    for (text, style) in title_runs(entries, mode, enabled) {
        // SAFETY: AppKit weight constants are plain CGFloat statics.
        let weight = unsafe { NSFontWeightRegular };
        let font = NSFont::monospacedDigitSystemFontOfSize_weight(size, weight);
        let color = match style {
            Style::Focused => NSColor::labelColor(),
            Style::Note => NSColor::secondaryLabelColor(),
        };
        // SAFETY: attribute keys are AppKit-provided static NSStrings.
        let keys: [&NSAttributedStringKey; 2] =
            unsafe { [NSFontAttributeName, NSForegroundColorAttributeName] };
        let font_obj: &AnyObject = font.as_ref();
        let color_obj: &AnyObject = color.as_ref();
        let attrs = NSDictionary::from_slices(&keys, &[font_obj, color_obj]);
        // SAFETY: attrs holds valid AppKit attribute values for these keys.
        let run = unsafe {
            NSAttributedString::initWithString_attributes(
                NSAttributedString::alloc(),
                &NSString::from_str(&text),
                Some(&attrs),
            )
        };
        out.appendAttributedString(&run);
    }
    Retained::into_super(out)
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
            assert_eq!(action_for_tag(*tag), Some(action.clone()));
        }
        assert_eq!(action_for_tag(99), None);
    }

    fn entry(name: &str, focused: bool, visible: bool, window_count: usize) -> WorkspaceEntry {
        WorkspaceEntry {
            name: name.into(),
            focused,
            visible,
            window_count,
        }
    }

    #[test]
    fn title_shows_only_the_focused_workspace() {
        let text =
            |runs: Vec<(String, Style)>| runs.into_iter().map(|(t, _)| t).collect::<String>();
        let ws = [
            entry("1", false, false, 1),
            entry("2", true, true, 1),
            entry("A", false, true, 2),
        ];
        assert_eq!(text(title_runs(&ws, Some("main"), true)), "2");
        assert_eq!(text(title_runs(&ws, Some("service"), true)), "2 [service]");
        assert_eq!(text(title_runs(&ws, None, false)), "2 (off)");
        assert_eq!(text(title_runs(&[], None, true)), "windoz");
    }

    #[test]
    fn menu_labels_are_bare_names() {
        assert_eq!(menu_label(&entry("A", false, true, 2)), "A");
        assert_eq!(menu_label(&entry("7", true, true, 0)), "7");
    }
}
