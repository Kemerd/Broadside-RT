# Paddles

Two paddles, a ball, a score. A complete little game of our own, written for this repository, to run through
Broadside-RT. No console SDK, no borrowed assets, no files but the ones you are looking at. GPL-3.0-or-later, like
everything else here.

**Status: not built or run yet.** The code is complete, and checked by reading only.

It is the smallest thing that still uses the whole path: an executable the loader maps, a Direct3D 12 device, a queue,
command lists, targets, a fence, presents, frame pacing and GameInput. Start here if you want to run a build of your
own, or if you need something to reproduce a fault with that you are allowed to share.

## Build

```
cd examples\paddles
cargo build --release
```

Windows cannot start `paddles.exe` by itself: it imports `d3d12_xs.dll` and `gameinput.dll` the way a console build
does, and those are what Broadside-RT answers for.

## Run

From this folder, with a `victory.exe` you built or downloaded:

```
victory run target\release\paddles.exe
victory run target\release\paddles.exe --execute
```

The first line only loads it and says where each import would come from. The second one plays.

| | Gamepad | Keyboard (no pad connected) |
| --- | --- | --- |
| Move | left stick or directional pad | W and S, or the up and down arrows |
| Serve, play again | A | Enter |
| Pause | Menu | Escape |
| Leave | View | Tab |

You are on the left. First to seven.

## The code

| File | What it does |
| --- | --- |
| `src/game.rs` | The game. No console calls. |
| `src/gfx.rs` | Direct3D 12. Every shape is a clear of a rectangle, so there are no shaders. |
| `src/pad.rs` | GameInput. |
| `src/com.rs` | Calls through a method table. |

The method offsets are the ones Broadside-RT answers at, not a console header's. A test title for shaders,
textures or sound would be a welcome next one.
