//! The gamepad, through GameInput. With no pad connected, Broadside-RT lets
//! the keyboard stand in for one, so this is the only input path needed.

use std::ptr::null_mut;

use crate::com::{Com, Failed, Hresult, This, method};
use crate::game::Input;

// GameInput exports its one function by number only.
#[link(name = "gameinput", kind = "raw-dylib")]
unsafe extern "system" {
    #[link_ordinal(1)]
    fn GameInputCreate(out: *mut This) -> Hresult;
}

/// The kind of reading asked for.
const GAMEPAD_KIND: u32 = 0x4_0000;

/// The buttons this game looks at.
const MENU: u32 = 0x1;
const VIEW: u32 = 0x2;
const A: u32 = 0x4;
const UP: u32 = 0x40;
const DOWN: u32 = 0x80;

/// Stick travel ignored around the middle: worn sticks rest off centre.
const DEAD_ZONE: f32 = 0.2;

/// A gamepad's state as GameInput writes it.
#[repr(C)]
#[derive(Clone, Copy, Default)]
struct PadState {
    buttons: u32,
    left_trigger: f32,
    right_trigger: f32,
    left_x: f32,
    left_y: f32,
    right_x: f32,
    right_y: f32,
}
const _: () = assert!(size_of::<PadState>() == 28);

/// The input object, and the buttons that were down last time.
pub struct Pad {
    input: Com,
    held: u32,
}

impl Pad {
    /// Opens the input object.
    pub fn open() -> Result<Pad, Failed> {
        let mut object = null_mut();
        // SAFETY: room for one pointer.
        let code = unsafe { GameInputCreate(&mut object) };
        Ok(Pad { input: Com::taken("GameInputCreate", code, object)?, held: 0 })
    }

    /// What the player asks for this frame. No pad reads as hands off.
    pub fn read(&mut self) -> Input {
        let state = self.state().unwrap_or_default();

        // A press counts on the frame it begins, not for as long as it lasts.
        let pressed = state.buttons & !self.held;
        self.held = state.buttons;

        // The stick points up with positive numbers, the picture's y grows
        // downwards. A value that is not a number is no movement.
        let stick = if state.left_y.is_finite() { state.left_y.clamp(-1.0, 1.0) } else { 0.0 };
        let stick = if stick.abs() < DEAD_ZONE { 0.0 } else { -stick };

        // The directional pad moves at full speed and wins over the stick.
        let axis = match (state.buttons & UP != 0, state.buttons & DOWN != 0) {
            (true, false) => -1.0,
            (false, true) => 1.0,
            _ => stick,
        };

        Input {
            axis,
            go: pressed & A != 0,
            pause: pressed & MENU != 0,
            quit: pressed & VIEW != 0,
        }
    }

    /// The newest gamepad reading's state, if there is one.
    fn state(&self) -> Option<PadState> {
        type CurrentReading =
            unsafe extern "system" fn(This, u32, This, *mut This) -> Hresult;
        type GamepadState = unsafe extern "system" fn(This, *mut PadState) -> bool;

        // GetCurrentReading, 0x20: any device's newest reading of the kind.
        let mut reading = null_mut();
        // SAFETY: a live input object and room for one pointer.
        let code = unsafe {
            let current: CurrentReading = method(self.input.get(), 0x20);
            current(self.input.get(), GAMEPAD_KIND, null_mut(), &mut reading)
        };
        let reading = Com::taken("GetCurrentReading", code, reading).ok()?;

        // GetGamepadState, 0xb0: false for a reading of some other kind.
        let mut state = PadState::default();
        // SAFETY: a live reading and room for a state.
        let written = unsafe {
            let gamepad: GamepadState = method(reading.get(), 0xb0);
            gamepad(reading.get(), &mut state)
        };
        written.then_some(state)
    }
}
