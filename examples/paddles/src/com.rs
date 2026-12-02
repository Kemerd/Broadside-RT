//! The little of COM this game needs: an owned interface pointer, and a call
//! through a method table by byte offset.
//!
//! The console's own headers are not ours to ship, so the interfaces are
//! called by offset. Each offset used is named next to its call, and is the
//! one Broadside-RT puts the method at (`crates/victory-gpu` and
//! `crates/victory-hle`).

use std::ffi::c_void;
use std::fmt;

/// An interface pointer as calls pass it.
pub type This = *mut c_void;

/// What a call answers: negative means it failed.
pub type Hresult = i32;

/// Where every COM object keeps `Release`.
const RELEASE: usize = 0x10;

/// An interface id, laid out as Windows has it.
#[repr(C)]
pub struct Guid(pub u32, pub u16, pub u16, pub [u8; 8]);

/// A call that did not work: which one, and its code.
#[derive(Debug)]
pub struct Failed {
    pub what: &'static str,
    pub code: Hresult,
}

impl fmt::Display for Failed {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} failed with {:#010x}", self.what, self.code)
    }
}

/// `Ok` for a code that is not negative, else which call it came from.
pub fn check(what: &'static str, code: Hresult) -> Result<(), Failed> {
    if code < 0 { Err(Failed { what, code }) } else { Ok(()) }
}

/// The method at `offset` bytes into the table of `object`.
///
/// # Safety
/// `object` is a live COM object, and `F` is the type of the method there.
pub unsafe fn method<F: Copy>(object: This, offset: usize) -> F {
    // Only function pointers are read this way.
    const { assert!(size_of::<F>() == size_of::<usize>()) };
    assert!(!object.is_null(), "a method called on no object");

    // The first word of an object points at its table.
    // SAFETY: the caller's promise.
    let address = unsafe {
        let table = object.cast::<*const u8>().read();
        assert!(!table.is_null(), "an object without a method table");
        table.add(offset).cast::<usize>().read()
    };

    // A null slot is a method that is not there: stopping beats jumping to 0.
    assert!(address != 0, "no method at {offset:#x}");
    // SAFETY: the same size (checked above), and the caller's promise.
    unsafe { std::mem::transmute_copy::<usize, F>(&address) }
}

/// An interface pointer this game owns one reference to.
pub struct Com(This);

impl Com {
    /// Takes over the pointer a creating call wrote. A call that says it
    /// worked and wrote nothing counts as failed.
    pub fn taken(what: &'static str, code: Hresult, object: This) -> Result<Com, Failed> {
        check(what, code)?;
        if object.is_null() {
            return Err(Failed { what, code });
        }
        Ok(Com(object))
    }

    /// The pointer, to pass to a call.
    pub fn get(&self) -> This {
        self.0
    }
}

impl Drop for Com {
    fn drop(&mut self) {
        // SAFETY: a live object (checked non-null in `taken`), and this is the
        // one reference we own.
        unsafe {
            let release: unsafe extern "system" fn(This) -> u32 = method(self.0, RELEASE);
            release(self.0);
        }
    }
}
