//! The game itself: two paddles, a ball and a score. No console calls in
//! here; it takes what the player asks for and fills rectangles.

use crate::gfx::{HEIGHT, Layer, Rect, WIDTH};

/// The court, in pixels.
const COURT_W: f32 = WIDTH as f32;
const COURT_H: f32 = HEIGHT as f32;
/// The walls along the top and bottom.
const WALL: f32 = 16.0;

const PADDLE_W: f32 = 24.0;
const PADDLE_H: f32 = 180.0;
/// From the side of the court to the back of a paddle.
const PADDLE_GAP: f32 = 96.0;
const BALL: f32 = 24.0;

/// Pixels a second. The computer is slower than the player: that is how it
/// can be beaten.
const PLAYER_SPEED: f32 = 1100.0;
const COMPUTER_SPEED: f32 = 620.0;
const BALL_SPEED: f32 = 800.0;
const BALL_FASTEST: f32 = 2000.0;
/// What each return multiplies the ball's speed by.
const RETURN_GAIN: f32 = 1.06;
/// The steepest return, in radians (about 55 degrees).
const STEEPEST: f32 = 0.96;

/// Points that win.
const WINNING: u32 = 7;
/// The longest step simulated at once: after a stall the game goes slower
/// instead of jumping.
const LONGEST_STEP: f32 = 0.05;

/// The spring a struck paddle recoils on: how stiff, and how damped.
const SPRING: f32 = 420.0;
const DAMPING: f32 = 22.0;
/// How fast a hit pushes a paddle back, in pixels a second.
const RECOIL: f32 = 380.0;

/// Colours, as red, green, blue and alpha.
pub const BACKGROUND: [f32; 4] = [0.03, 0.04, 0.07, 1.0];
const COLORS: [[f32; 4]; LAYERS] = [
    [0.14, 0.17, 0.24, 1.0], // walls and net
    [0.45, 0.50, 0.60, 1.0], // score
    [0.20, 0.80, 0.95, 1.0], // the player
    [0.98, 0.45, 0.35, 1.0], // the computer
    [0.97, 0.97, 0.99, 1.0], // the ball and the pause sign
];

/// The layers, from back to front.
const LAYERS: usize = 5;
const COURT: usize = 0;
const SCORE: usize = 1;
const PLAYER: usize = 2;
const COMPUTER: usize = 3;
const FRONT: usize = 4;

/// The digits in three columns and five rows; a row's highest bit is left.
const DIGITS: [[u8; 5]; 10] = [
    [0b111, 0b101, 0b101, 0b101, 0b111],
    [0b010, 0b110, 0b010, 0b010, 0b111],
    [0b111, 0b001, 0b111, 0b100, 0b111],
    [0b111, 0b001, 0b111, 0b001, 0b111],
    [0b101, 0b101, 0b111, 0b001, 0b001],
    [0b111, 0b100, 0b111, 0b001, 0b111],
    [0b111, 0b100, 0b111, 0b101, 0b111],
    [0b111, 0b001, 0b001, 0b001, 0b001],
    [0b111, 0b101, 0b111, 0b101, 0b111],
    [0b111, 0b101, 0b111, 0b001, 0b111],
];
/// The side of one block of a digit.
const BLOCK: f32 = 22.0;

/// What the player asks for in a frame.
#[derive(Clone, Copy, Default)]
pub struct Input {
    /// From -1 (up) to 1 (down).
    pub axis: f32,
    /// Serve, or start again.
    pub go: bool,
    pub pause: bool,
    pub quit: bool,
}

#[derive(Clone, Copy, PartialEq)]
enum Phase {
    /// The ball waits in the middle.
    Serve,
    Play,
    Paused,
    /// Somebody won.
    Over,
}

/// A paddle: its middle, and the spring it recoils on.
#[derive(Clone, Copy)]
struct Paddle {
    y: f32,
    /// How far behind its line it stands, and how fast that changes.
    recoil: f32,
    recoil_speed: f32,
}

impl Paddle {
    const fn new() -> Paddle {
        Paddle { y: COURT_H / 2.0, recoil: 0.0, recoil_speed: 0.0 }
    }

    /// Moves by `by` pixels, kept between the walls.
    fn slide(&mut self, by: f32) {
        let reach = WALL + PADDLE_H / 2.0;
        self.y = (self.y + by).clamp(reach, COURT_H - reach);
    }

    /// One step of the spring, with the speed taken first: steady at any step
    /// this game takes.
    fn settle(&mut self, dt: f32) {
        self.recoil_speed -= (SPRING * self.recoil + DAMPING * self.recoil_speed) * dt;
        self.recoil += self.recoil_speed * dt;
    }
}

pub struct Game {
    phase: Phase,
    player: Paddle,
    computer: Paddle,
    /// The ball's middle and its speed.
    ball: [f32; 2],
    speed: [f32; 2],
    /// The player's points and the computer's.
    score: [u32; 2],
    /// Which way the next serve goes: -1 to the player, 1 to the computer.
    serve: f32,
    /// The state of the random numbers; never 0.
    seed: u32,
    /// Seconds played, for what blinks.
    time: f32,
    layers: Vec<Layer>,
}

impl Game {
    pub fn new() -> Game {
        // The layers are kept from frame to frame, so that drawing settles
        // down to no allocation at all.
        let layers =
            COLORS.iter().map(|&color| Layer { color, rects: Vec::with_capacity(64) }).collect();
        Game {
            phase: Phase::Serve,
            player: Paddle::new(),
            computer: Paddle::new(),
            ball: [COURT_W / 2.0, COURT_H / 2.0],
            speed: [0.0, 0.0],
            score: [0, 0],
            serve: -1.0,
            seed: 0x2545_f491,
            time: 0.0,
            layers,
        }
    }

    /// Moves the game on by `dt` seconds.
    pub fn step(&mut self, input: Input, dt: f32) {
        // A step that is not a number, or runs backwards, is none.
        let dt = if dt.is_finite() { dt.clamp(0.0, LONGEST_STEP) } else { 0.0 };

        if input.pause {
            self.phase = match self.phase {
                Phase::Play => Phase::Paused,
                Phase::Paused => Phase::Play,
                other => other,
            };
        }
        if self.phase == Phase::Paused {
            return;
        }
        self.time += dt;

        if input.go {
            match self.phase {
                Phase::Serve => self.begin_rally(),
                Phase::Over => self.begin_match(),
                Phase::Play | Phase::Paused => {}
            }
        }

        // Paddles move in every phase that is left, so a player can warm up.
        self.player.slide(input.axis.clamp(-1.0, 1.0) * PLAYER_SPEED * dt);
        self.computer_moves(dt);
        self.player.settle(dt);
        self.computer.settle(dt);

        if self.phase == Phase::Play {
            self.ball_moves(dt);
        }
    }

    /// Puts the score back and waits for a serve.
    fn begin_match(&mut self) {
        self.score = [0, 0];
        self.phase = Phase::Serve;
    }

    /// Serves from the middle, at a slight angle.
    fn begin_rally(&mut self) {
        let angle = (self.random() - 0.5) * STEEPEST;
        self.speed = [self.serve * BALL_SPEED * angle.cos(), BALL_SPEED * angle.sin()];
        self.phase = Phase::Play;
    }

    /// The computer follows a ball that comes its way, else goes home.
    fn computer_moves(&mut self, dt: f32) {
        let coming = self.phase == Phase::Play && self.speed[0] > 0.0;
        let goal = if coming { self.ball[1] } else { COURT_H / 2.0 };
        let most = COMPUTER_SPEED * dt;
        self.computer.slide((goal - self.computer.y).clamp(-most, most));
    }

    /// One step of the ball, with its bounces.
    fn ball_moves(&mut self, dt: f32) {
        const HALF: f32 = BALL / 2.0;
        let from = self.ball;
        self.ball[0] += self.speed[0] * dt;
        self.ball[1] += self.speed[1] * dt;

        // Walls: sent back inside, whichever way it was going.
        let (top, bottom) = (WALL + HALF, COURT_H - WALL - HALF);
        if self.ball[1] < top {
            self.ball[1] = top;
            self.speed[1] = self.speed[1].abs();
        } else if self.ball[1] > bottom {
            self.ball[1] = bottom;
            self.speed[1] = -self.speed[1].abs();
        }

        // Paddles: the line the ball's middle is on when the two touch. What
        // counts is that the line was crossed in this step, so that a fast
        // ball cannot pass through between two frames.
        let left = PADDLE_GAP + PADDLE_W + HALF;
        let right = COURT_W - left;
        if self.speed[0] < 0.0 && from[0] >= left && self.ball[0] < left {
            let y = crossing(from, self.ball, left);
            if let Some(offset) = hit(self.player.y, y) {
                self.player.recoil_speed = RECOIL;
                self.bounce([left, y], offset, 1.0);
            }
        } else if self.speed[0] > 0.0 && from[0] <= right && self.ball[0] > right {
            let y = crossing(from, self.ball, right);
            if let Some(offset) = hit(self.computer.y, y) {
                self.computer.recoil_speed = RECOIL;
                self.bounce([right, y], offset, -1.0);
            }
        }

        // Off the court: a point for the other side.
        if self.ball[0] < -BALL {
            self.point(1);
        } else if self.ball[0] > COURT_W + BALL {
            self.point(0);
        }
    }

    /// Sends the ball back from `at`, towards `side` (-1 left, 1 right): the
    /// further from the paddle's middle it was hit, the steeper.
    fn bounce(&mut self, at: [f32; 2], offset: f32, side: f32) {
        let speed = (self.speed[0].hypot(self.speed[1]) * RETURN_GAIN).min(BALL_FASTEST);
        let angle = offset * STEEPEST;
        self.ball = at;
        self.speed = [side * speed * angle.cos(), speed * angle.sin()];
    }

    /// A point for `winner` (0 the player, 1 the computer). The loser of the
    /// point is served to.
    fn point(&mut self, winner: usize) {
        self.score[winner] += 1;
        self.serve = if winner == 0 { 1.0 } else { -1.0 };
        self.ball = [COURT_W / 2.0, COURT_H / 2.0];
        self.speed = [0.0, 0.0];
        self.phase = if self.score[winner] >= WINNING { Phase::Over } else { Phase::Serve };
    }

    /// The next random number, from 0 up to 1 (xorshift: plenty for a serve).
    fn random(&mut self) -> f32 {
        self.seed ^= self.seed << 13;
        self.seed ^= self.seed >> 17;
        self.seed ^= self.seed << 5;
        (self.seed >> 8) as f32 / (1u32 << 24) as f32
    }

    /// The picture: rectangles by layer, from back to front.
    pub fn paint(&mut self) -> &[Layer] {
        for layer in &mut self.layers {
            layer.rects.clear();
        }

        // The walls, and the net as a row of dashes.
        self.fill(COURT, 0.0, 0.0, COURT_W, WALL);
        self.fill(COURT, 0.0, COURT_H - WALL, COURT_W, WALL);
        let mut y = WALL + 18.0;
        while y < COURT_H - WALL {
            self.fill(COURT, COURT_W / 2.0 - 4.0, y, 8.0, 28.0);
            y += 56.0;
        }

        // The score. The winner's blinks when the match is over.
        let lit = (self.time * 3.0) as u32 % 2 == 0;
        for side in 0..2 {
            let won = self.phase == Phase::Over && self.score[side] >= WINNING;
            if !won || lit {
                let x = COURT_W / 2.0 + if side == 0 { -200.0 } else { 200.0 };
                self.digit(self.score[side], x, 72.0);
            }
        }

        // The paddles, each pushed back from its line by its spring.
        let top = self.player.y - PADDLE_H / 2.0;
        self.fill(PLAYER, PADDLE_GAP - self.player.recoil, top, PADDLE_W, PADDLE_H);
        let top = self.computer.y - PADDLE_H / 2.0;
        let x = COURT_W - PADDLE_GAP - PADDLE_W + self.computer.recoil;
        self.fill(COMPUTER, x, top, PADDLE_W, PADDLE_H);

        // The ball blinks while it waits for a serve, and is gone at the end.
        let shown = match self.phase {
            Phase::Play | Phase::Paused => true,
            Phase::Serve => lit,
            Phase::Over => false,
        };
        if shown {
            let [x, y] = self.ball;
            self.fill(FRONT, x - BALL / 2.0, y - BALL / 2.0, BALL, BALL);
        }

        // Two bars across the middle: paused.
        if self.phase == Phase::Paused {
            let (x, y) = (COURT_W / 2.0, COURT_H / 2.0);
            self.fill(FRONT, x - 60.0, y - 80.0, 40.0, 160.0);
            self.fill(FRONT, x + 20.0, y - 80.0, 40.0, 160.0);
        }

        &self.layers
    }

    /// One digit, centred on `x`, its top at `y`.
    fn digit(&mut self, value: u32, x: f32, y: f32) {
        // Scores stop at `WINNING`; anything else shows its last digit.
        let rows = DIGITS[(value % 10) as usize];
        let left = x - BLOCK * 1.5;
        for (row, bits) in rows.into_iter().enumerate() {
            for column in 0..3 {
                if bits & (0b100 >> column) != 0 {
                    let (x, y) = (left + column as f32 * BLOCK, y + row as f32 * BLOCK);
                    self.fill(SCORE, x, y, BLOCK, BLOCK);
                }
            }
        }
    }

    /// Adds a rectangle to a layer, cut to the picture. One with no area left
    /// is dropped.
    fn fill(&mut self, layer: usize, x: f32, y: f32, w: f32, h: f32) {
        let rect = Rect {
            left: x.round().clamp(0.0, COURT_W) as i32,
            top: y.round().clamp(0.0, COURT_H) as i32,
            right: (x + w).round().clamp(0.0, COURT_W) as i32,
            bottom: (y + h).round().clamp(0.0, COURT_H) as i32,
        };
        if rect.left < rect.right
            && rect.top < rect.bottom
            && let Some(layer) = self.layers.get_mut(layer)
        {
            layer.rects.push(rect);
        }
    }
}

/// How high the ball was when its middle crossed the upright line at `x`.
fn crossing(from: [f32; 2], to: [f32; 2], x: f32) -> f32 {
    let run = to[0] - from[0];
    // A ball that went nowhere crossed where it is.
    if run == 0.0 {
        return to[1];
    }
    let part = ((x - from[0]) / run).clamp(0.0, 1.0);
    from[1] + (to[1] - from[1]) * part
}

/// Where a ball at `ball` meets a paddle at `paddle`, from -1 (its top) to 1
/// (its bottom), or `None` for a miss.
fn hit(paddle: f32, ball: f32) -> Option<f32> {
    let reach = (PADDLE_H + BALL) / 2.0;
    let offset = (ball - paddle) / reach;
    (offset.abs() <= 1.0).then_some(offset)
}
