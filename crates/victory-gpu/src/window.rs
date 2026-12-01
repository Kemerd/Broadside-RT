//! What the runtime (`victory_hle`, which this crate cannot call) does for
//! the address window of the title's memory, [4 GiB, 2^37): the room it holds
//! there for the title's own reservation, and the lines that say what
//! appeared in the window while Streamline and the host device were made.

use std::sync::OnceLock;

/// The runtime's side ([`use_title_window`]).
pub struct TitleWindow {
    /// Says what appeared in the window since the last step (walks it).
    pub step: fn(&'static str),
    /// Gives the room held for the title back, for a request of ours the
    /// window has no place for; whether there was any.
    pub give_room: fn() -> bool,
}

static HOOKS: OnceLock<TitleWindow> = OnceLock::new();

/// Set once, before Streamline is loaded; without it both calls do nothing.
pub fn use_title_window(hooks: TitleWindow) {
    let _ = HOOKS.set(hooks);
}

pub(crate) fn step(what: &'static str) {
    if let Some(hooks) = HOOKS.get() {
        (hooks.step)(what);
    }
}

pub(crate) fn give_room() -> bool {
    HOOKS.get().is_some_and(|hooks| (hooks.give_room)())
}
