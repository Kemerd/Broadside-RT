//! Paddles: a small game of our own, to run through Broadside-RT. See the
//! README beside it for how to build and start it.

// The console is 64-bit Windows; nothing here means anything elsewhere.
#![cfg(all(windows, target_pointer_width = "64"))]

mod com;
mod game;
mod gfx;
mod pad;

use std::time::Instant;

use com::Failed;

fn main() {
    if let Err(failed) = play() {
        eprintln!("paddles: {failed}");
        std::process::exit(1);
    }
}

/// Runs the game until the player leaves.
fn play() -> Result<(), Failed> {
    let mut gfx = gfx::Gfx::new()?;
    let mut pad = pad::Pad::open()?;
    let mut game = game::Game::new();
    let mut last = Instant::now();

    println!("paddles: A serves, Menu pauses, View leaves");
    loop {
        // Input is read right after the wait, as late as it can be.
        gfx.wait()?;
        let input = pad.read();
        if input.quit {
            return Ok(());
        }

        // The time that really passed, so that the game runs at the same
        // speed whatever the frame rate is.
        let now = Instant::now();
        let dt = now.duration_since(last).as_secs_f32();
        last = now;

        game.step(input, dt);
        gfx.draw(game::BACKGROUND, game.paint())?;
    }
}
