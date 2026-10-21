//! Global hotkeys via Carbon `RegisterEventHotKey`. No Input Monitoring permission needed.
//! Main thread only.

use std::ffi::c_void;

use windoz_types::{Hotkey, HotkeyId, Modifiers, PlatformEvent};

use crate::ffi::{
    self, EventHandlerCallRef, EventHandlerRef, EventHotKeyID, EventHotKeyRef, EventRef, OSStatus,
};
use crate::main_state::with_main;

const SIGNATURE: u32 = ffi::fourcc(b"wndz");

/// windoz `Modifiers` → Carbon modifier mask.
pub fn carbon_modifiers(m: Modifiers) -> u32 {
    let mut out = 0;
    if m.contains(Modifiers::CMD) {
        out |= ffi::cmdKey;
    }
    if m.contains(Modifiers::ALT) {
        out |= ffi::optionKey;
    }
    if m.contains(Modifiers::CTRL) {
        out |= ffi::controlKey;
    }
    if m.contains(Modifiers::SHIFT) {
        out |= ffi::shiftKey;
    }
    out
}

pub struct Hotkeys {
    handler: EventHandlerRef,
    registered: Vec<(HotkeyId, EventHotKeyRef)>,
}

impl Default for Hotkeys {
    fn default() -> Self {
        Self {
            handler: std::ptr::null_mut(),
            registered: Vec::new(),
        }
    }
}

unsafe extern "C" fn hotkey_handler(
    _call: EventHandlerCallRef,
    event: EventRef,
    _user_data: *mut c_void,
) -> OSStatus {
    tracing::trace!("carbon hotkey handler invoked");
    let mut hk = EventHotKeyID::default();
    // SAFETY: event is valid for the callback; output buffer matches typeEventHotKeyID.
    let status = unsafe {
        ffi::GetEventParameter(
            event,
            ffi::kEventParamDirectObject,
            ffi::typeEventHotKeyID,
            std::ptr::null_mut(),
            std::mem::size_of::<EventHotKeyID>(),
            std::ptr::null_mut(),
            &mut hk as *mut EventHotKeyID as *mut c_void,
        )
    };
    if status != ffi::noErr || hk.signature != SIGNATURE {
        return ffi::eventNotHandledErr;
    }
    let id = hk.id;
    tracing::debug!(id, "hotkey pressed");
    with_main(|m| m.shared.send(PlatformEvent::Hotkey { id }));
    ffi::noErr
}

impl Hotkeys {
    fn ensure_handler(&mut self) -> bool {
        if !self.handler.is_null() {
            return true;
        }
        let spec = ffi::EventTypeSpec {
            event_class: ffi::kEventClassKeyboard,
            event_kind: ffi::kEventHotKeyPressed,
        };
        let mut handler: EventHandlerRef = std::ptr::null_mut();
        // SAFETY: valid target, handler and spec; handler ref written on success.
        let status = unsafe {
            ffi::InstallEventHandler(
                ffi::GetApplicationEventTarget(),
                hotkey_handler,
                1,
                &spec,
                std::ptr::null_mut(),
                &mut handler,
            )
        };
        if status != ffi::noErr {
            tracing::error!(status, "InstallEventHandler failed");
            return false;
        }
        self.handler = handler;
        true
    }

    /// Replace the whole registered set.
    pub fn replace(&mut self, list: &[(HotkeyId, Hotkey)]) {
        self.unregister_all();
        if list.is_empty() || !self.ensure_handler() {
            return;
        }
        for (id, hk) in list {
            let mut r: EventHotKeyRef = std::ptr::null_mut();
            // SAFETY: plain value arguments; r written on success.
            let status = unsafe {
                ffi::RegisterEventHotKey(
                    u32::from(hk.key_code),
                    carbon_modifiers(hk.modifiers),
                    EventHotKeyID {
                        signature: SIGNATURE,
                        id: *id,
                    },
                    ffi::GetApplicationEventTarget(),
                    0,
                    &mut r,
                )
            };
            if status == ffi::noErr && !r.is_null() {
                self.registered.push((*id, r));
            } else {
                // -9878 = eventHotKeyExistsErr: another app owns this combo.
                tracing::warn!(
                    id,
                    key = hk.key_code,
                    mods = hk.modifiers.0,
                    status,
                    "RegisterEventHotKey failed"
                );
            }
        }
        tracing::debug!(count = self.registered.len(), "hotkeys registered");
    }

    pub fn unregister_all(&mut self) {
        for (_, r) in self.registered.drain(..) {
            // SAFETY: r came from RegisterEventHotKey.
            unsafe { ffi::UnregisterEventHotKey(r) };
        }
    }

    pub fn uninstall(&mut self) {
        self.unregister_all();
        if !self.handler.is_null() {
            // SAFETY: handler came from InstallEventHandler.
            unsafe { ffi::RemoveEventHandler(self.handler) };
            self.handler = std::ptr::null_mut();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hyper_maps_to_all_carbon_masks() {
        let m = Modifiers::CMD | Modifiers::ALT | Modifiers::CTRL | Modifiers::SHIFT;
        assert_eq!(carbon_modifiers(m), 256 | 512 | 2048 | 4096);
    }

    #[test]
    fn single_modifiers() {
        assert_eq!(carbon_modifiers(Modifiers::ALT), 2048);
        assert_eq!(carbon_modifiers(Modifiers::CTRL), 4096);
        assert_eq!(carbon_modifiers(Modifiers::empty()), 0);
    }
}
