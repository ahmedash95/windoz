//! Hand-written bindings for APIs the `objc2-*` crates don't cover: the private
//! `_AXUIElementGetWindow`, Carbon hotkeys, CoreAudio, libdispatch's main queue.

#![allow(non_upper_case_globals, non_snake_case, dead_code)]

use std::ffi::c_void;

pub type OSStatus = i32;

/// Four-char code helper (`'keyb'` style constants).
pub const fn fourcc(s: &[u8; 4]) -> u32 {
    ((s[0] as u32) << 24) | ((s[1] as u32) << 16) | ((s[2] as u32) << 8) | (s[3] as u32)
}

// ---------------------------------------------------------------------------------------------
// Private Accessibility API
// ---------------------------------------------------------------------------------------------

#[link(name = "ApplicationServices", kind = "framework")]
extern "C" {
    /// Returns the CGWindowID backing an AX window element. Private but stable for a decade;
    /// AeroSpace, yabai, Hammerspoon and Rectangle all rely on it.
    pub fn _AXUIElementGetWindow(element: *const c_void, out: *mut u32) -> i32;
}

// ---------------------------------------------------------------------------------------------
// Carbon hotkeys
// ---------------------------------------------------------------------------------------------

pub type EventTargetRef = *mut c_void;
pub type EventHandlerRef = *mut c_void;
pub type EventHandlerCallRef = *mut c_void;
pub type EventRef = *mut c_void;
pub type EventHotKeyRef = *mut c_void;

#[repr(C)]
#[derive(Debug, Clone, Copy)]
pub struct EventTypeSpec {
    pub event_class: u32,
    pub event_kind: u32,
}

#[repr(C)]
#[derive(Debug, Clone, Copy, Default)]
pub struct EventHotKeyID {
    pub signature: u32,
    pub id: u32,
}

pub type EventHandlerUPP =
    unsafe extern "C" fn(EventHandlerCallRef, EventRef, *mut c_void) -> OSStatus;

pub const kEventClassKeyboard: u32 = fourcc(b"keyb");
pub const kEventHotKeyPressed: u32 = 5;
pub const kEventParamDirectObject: u32 = fourcc(b"----");
pub const typeEventHotKeyID: u32 = fourcc(b"hkid");
pub const noErr: OSStatus = 0;
pub const eventNotHandledErr: OSStatus = -9874;

// Carbon modifier masks (Events.h)
pub const cmdKey: u32 = 1 << 8;
pub const shiftKey: u32 = 1 << 9;
pub const optionKey: u32 = 1 << 11;
pub const controlKey: u32 = 1 << 12;

#[link(name = "Carbon", kind = "framework")]
extern "C" {
    pub fn GetApplicationEventTarget() -> EventTargetRef;
    pub fn InstallEventHandler(
        target: EventTargetRef,
        handler: EventHandlerUPP,
        num_types: usize,
        list: *const EventTypeSpec,
        user_data: *mut c_void,
        out_ref: *mut EventHandlerRef,
    ) -> OSStatus;
    pub fn RemoveEventHandler(handler: EventHandlerRef) -> OSStatus;
    pub fn RegisterEventHotKey(
        key_code: u32,
        modifiers: u32,
        id: EventHotKeyID,
        target: EventTargetRef,
        options: u32,
        out_ref: *mut EventHotKeyRef,
    ) -> OSStatus;
    pub fn UnregisterEventHotKey(hotkey: EventHotKeyRef) -> OSStatus;
    pub fn GetEventParameter(
        event: EventRef,
        name: u32,
        desired_type: u32,
        actual_type: *mut u32,
        buffer_size: usize,
        actual_size: *mut usize,
        data: *mut c_void,
    ) -> OSStatus;
}

// ---------------------------------------------------------------------------------------------
// CoreAudio
// ---------------------------------------------------------------------------------------------

pub type AudioObjectID = u32;

#[repr(C)]
#[derive(Debug, Clone, Copy)]
pub struct AudioObjectPropertyAddress {
    pub selector: u32,
    pub scope: u32,
    pub element: u32,
}

pub const kAudioObjectSystemObject: AudioObjectID = 1;
pub const kAudioHardwarePropertyDefaultOutputDevice: u32 = fourcc(b"dOut");
pub const kAudioObjectPropertyScopeGlobal: u32 = fourcc(b"glob");
pub const kAudioDevicePropertyScopeOutput: u32 = fourcc(b"outp");
pub const kAudioObjectPropertyElementMain: u32 = 0;
/// `kAudioHardwareServiceDeviceProperty_VirtualMainVolume` (AudioToolbox)
pub const kAudioHardwareServiceDeviceProperty_VirtualMainVolume: u32 = fourcc(b"vmvc");
pub const kAudioDevicePropertyVolumeScalar: u32 = fourcc(b"volm");
pub const kAudioDevicePropertyMute: u32 = fourcc(b"mute");

#[link(name = "CoreAudio", kind = "framework")]
extern "C" {
    pub fn AudioObjectHasProperty(
        id: AudioObjectID,
        address: *const AudioObjectPropertyAddress,
    ) -> u8;
    pub fn AudioObjectIsPropertySettable(
        id: AudioObjectID,
        address: *const AudioObjectPropertyAddress,
        out_is_settable: *mut u8,
    ) -> OSStatus;
    pub fn AudioObjectGetPropertyData(
        id: AudioObjectID,
        address: *const AudioObjectPropertyAddress,
        qualifier_size: u32,
        qualifier: *const c_void,
        io_data_size: *mut u32,
        out_data: *mut c_void,
    ) -> OSStatus;
    pub fn AudioObjectSetPropertyData(
        id: AudioObjectID,
        address: *const AudioObjectPropertyAddress,
        qualifier_size: u32,
        qualifier: *const c_void,
        data_size: u32,
        data: *const c_void,
    ) -> OSStatus;
}

// The VirtualMainVolume property is implemented by AudioToolbox's AudioHardwareService.
#[link(name = "AudioToolbox", kind = "framework")]
extern "C" {}

// SMAppService lives here; we talk to it through the ObjC runtime.
#[link(name = "ServiceManagement", kind = "framework")]
extern "C" {}

// ---------------------------------------------------------------------------------------------
// libdispatch / pthread
// ---------------------------------------------------------------------------------------------

#[repr(C)]
pub struct DispatchQueueOpaque {
    _private: [u8; 0],
}

pub const DISPATCH_TIME_NOW: u64 = 0;

extern "C" {
    pub static _dispatch_main_q: DispatchQueueOpaque;
    pub fn dispatch_async_f(
        queue: *const DispatchQueueOpaque,
        context: *mut c_void,
        work: unsafe extern "C" fn(*mut c_void),
    );
    pub fn dispatch_after_f(
        when: u64,
        queue: *const DispatchQueueOpaque,
        context: *mut c_void,
        work: unsafe extern "C" fn(*mut c_void),
    );
    pub fn dispatch_time(when: u64, delta: i64) -> u64;
    pub fn pthread_main_np() -> i32;
}

// ---------------------------------------------------------------------------------------------
// CoreGraphics bits missing or awkward in objc2-core-graphics
// ---------------------------------------------------------------------------------------------

#[link(name = "CoreGraphics", kind = "framework")]
extern "C" {
    /// `CGEventSourceButtonState(kCGEventSourceStateCombinedSessionState, kCGMouseButtonLeft)`
    pub fn CGEventSourceButtonState(state_id: i32, button: u32) -> bool;
}
pub const kCGEventSourceStateCombinedSessionState: i32 = 0;
pub const kCGMouseButtonLeft: u32 = 0;
