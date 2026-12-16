//! 분석·생성 중 큰 그림의 테두리를 도는 불꽃 고리.
//! 발화점 둘이 테두리를 돌며 불티를 주로 뒤쪽으로 뿌리고, 식어 가는 잔상이 남는다.
//! 그림 하나가 끝나면 뒤로 넓게 터져 떨어지며 식고, 취소·실패는 뿜기를 멈추며 옅어진다.

use crate::bloom::Vertex;
use eframe::egui::{self, Color32, Pos2, Rect, Vec2, pos2, vec2};
use std::collections::VecDeque;
use std::f32::consts::{FRAC_PI_2, PI};

/// 도는 속도. 0·1.5·3·4.5·6초의 값이고 둘레가 `BASE_LOOP`인 테두리의 초당 거리다
const ROTATE: [f32; 5] = [159.0, 278.0, 435.0, 636.0, 900.0];
/// 튀는 속도의 배율(같은 시각)
const FLING: [f32; 5] = [0.34, 0.52, 0.85, 1.0, 1.15];
const CURVE_STEP: f32 = 1.5;
/// 불티가 다 커지는 시간
const GROW: f32 = 4.0;
/// 잔상이 남는 시간
const TAIL: f32 = 1.5;
/// 발화점의 처음 반지름과 다 자란 반지름
const DOT: (f32, f32) = (0.5, 2.0);
const BASE_LOOP: f32 = 1176.0;
/// 완료 뒤와 취소 뒤에 발화점이 사라지는 시간
const STOP_DONE: f32 = 0.25;
const STOP_CANCEL: f32 = 0.8;
/// 고리를 그림 바깥으로 내보내는 거리. 그림 위에 겹치면 밝은 그림에서 잔상이 묻힌다
const OUTSET: f32 = 2.5;
/// 번지는 빛의 세기(어두운 테마, 밝은 테마)
const BLOOM: (f32, f32) = (0.42, 0.47);
/// 번지는 빛을 그리는 칸이 그림 밖으로 더 나가는 거리
const BLOOM_ROOM: f32 = 150.0;
/// 밝은 바탕에서는 가는 선이 묻히므로 그만큼 굵고 진하게 그린다
const LIGHT_BOOST: f32 = 1.6;
const LIGHT_THICK: f32 = 1.3;
/// 터진 뒤 아직 진행 중이면 이만큼 지나 다시 붙는다. 그림 완료와 작업 끝이 따로 와도 고리가 깜빡 켜지지 않는다
const REIGNITE: f32 = 0.6;
/// 한 화면에 그리는 불티의 상한
const MOST: usize = 2600;

#[derive(Clone, Copy)]
struct Spark {
    at: Pos2,
    velocity: Vec2,
    age: f32,
    life: f32,
    size: f32,
    gravity: f32,
    /// 1초 뒤에 남는 속도의 비율
    drag: f32,
    /// 꼬리 길이(속도에 곱하는 시간)
    tail: f32,
    fork: bool,
    delay: f32,
}

#[derive(Clone, Copy, PartialEq)]
enum End {
    Done,
    Cancel,
}

#[derive(Default)]
pub struct Ring {
    work: String,
    /// 돌기 시작한 뒤 흐른 시간. `None`이면 돌지 않는다
    age: Option<f32>,
    head: f32,
    owed: [f32; 4],
    sparks: Vec<Spark>,
    /// 잔상: (테두리 위 거리, 지난 시간)
    trail: VecDeque<(f32, f32)>,
    /// 뿜기를 멈춘 까닭과 지난 시간
    ending: Option<(End, f32)>,
    /// 그림이 끝나 터뜨려야 하는 작품
    burst_for: Option<String>,
    frame: Option<Rect>,
    pass: u64,
    seed: u32,
}

impl Ring {
    /// 이 작품의 그림 하나(또는 분석)가 끝났다
    pub fn complete(&mut self, work: &str) {
        self.burst_for = Some(work.to_owned());
    }

    fn clear(&mut self) {
        self.age = None;
        self.ending = None;
        self.sparks.clear();
        self.trail.clear();
        self.owed = [0.0; 4];
        self.frame = None;
    }

    /// 0 이상 1 미만의 고르지 않은 수. 모양에만 쓰므로 가벼운 것으로 충분하다
    fn random(&mut self) -> f32 {
        let mut x = self.seed.max(1);
        x ^= x << 13;
        x ^= x >> 17;
        x ^= x << 5;
        self.seed = x;
        (x >> 8) as f32 / (1u32 << 24) as f32
    }

    fn between(&mut self, low: f32, high: f32) -> f32 {
        low + (high - low) * self.random()
    }

    /// `picture`의 테두리에 고리를 그린다. `running`은 이 작품이 분석·생성 중인지
    pub fn show(&mut self, ui: &egui::Ui, work: &str, picture: Rect, running: bool) {
        let ctx = ui.ctx();
        let pass = ctx.cumulative_pass_nr();
        // 다른 작품이나 다른 화면에 다녀왔으면 남은 불티는 버린다
        if self.work != work || pass > self.pass + 2 {
            self.clear();
            self.work = work.to_owned();
        }
        let same_pass = pass == self.pass;
        self.pass = pass;
        let burst = self.burst_for.take().is_some_and(|w| w == work);
        let again = match self.ending {
            Some((End::Done, elapsed)) => elapsed >= REIGNITE,
            Some((End::Cancel, _)) => true,
            None => false,
        };
        if running && (self.age.is_none() || again) && !burst {
            self.age = Some(0.0);
            self.ending = None;
            self.head = 0.0;
            self.trail.clear();
        }
        if self.age.is_none() && self.sparks.is_empty() {
            self.frame = None;
            return;
        }
        // 창이 뒤에 있으면 그 모습 그대로 멈춘다(다른 일로 다시 그려져도 움직이지 않는다)
        let moving = ctx.input(|i| i.viewport().focused) != Some(false) || cfg!(feature = "tour");
        let dt = if same_pass || !moving {
            0.0
        } else {
            ctx.input(|i| i.unstable_dt).min(1.0 / 30.0)
        };
        // 그림의 비율이 바뀌어도 테두리는 미끄러지듯 따라간다
        let follow = 1.0 - (-dt * 14.0).exp();
        let frame = match self.frame {
            Some(old) => Rect::from_min_max(
                old.min + (picture.min - old.min) * follow,
                old.max + (picture.max - old.max) * follow,
            ),
            None => picture,
        };
        self.frame = Some(frame);
        let path = Path::new(
            frame.expand(OUTSET),
            crate::theme::radius().max(8.0) + OUTSET,
        );
        // 큰 화면에서는 불티도 조금 크게 튄다
        let scale = (path.length / BASE_LOOP).clamp(0.75, 1.5);
        if !running && self.ending.is_none() && self.age.is_some() && !burst {
            self.ending = Some((End::Cancel, 0.0));
        }
        if burst && self.age.is_some() {
            self.burst(&path, scale);
        }
        self.step(&path, scale, dt);
        let seed = self.seed;
        self.paint(ui, &path);
        if moving {
            // 진행 막대(`widgets::comet`)와 같은 간격이면 충분하다. 고주사율 화면에서도 더 자주 그리지 않는다
            ctx.request_repaint_after(std::time::Duration::from_millis(16));
        } else {
            // 깜빡임도 멈춘다
            self.seed = seed;
        }
    }

    fn step(&mut self, path: &Path, scale: f32, dt: f32) {
        for trail in &mut self.trail {
            trail.1 += dt;
        }
        while self.trail.front().is_some_and(|t| t.1 >= TAIL) {
            self.trail.pop_front();
        }
        if let Some((_, elapsed)) = &mut self.ending {
            *elapsed += dt;
        }
        if let Some(age) = self.age {
            let age = age + dt;
            self.age = Some(age);
            let rate = self.rate();
            if rate > 0.0 {
                self.head += curve(&ROTATE, age) * path.length / BASE_LOOP * dt;
                let power = power(age);
                let fling = curve(&FLING, age);
                let half = path.length / 2.0;
                for (i, at) in [self.head, self.head + half].into_iter().enumerate() {
                    self.owed[i] += (25.0 + 520.0 * power * power) * rate * dt;
                    while self.owed[i] >= 1.0 {
                        self.owed[i] -= 1.0;
                        self.spray(path, at, power, fling, scale);
                    }
                    // 발화점이 홀로 보이지 않도록 바로 둘레에 작은 불티를 촘촘히 둔다
                    self.owed[i + 2] += 90.0 * rate * dt;
                    while self.owed[i + 2] >= 1.0 {
                        self.owed[i + 2] -= 1.0;
                        self.cover(path, at, power);
                    }
                }
                if self.ending.is_none() {
                    self.trail.push_back((self.head, 0.0));
                }
            } else if self.sparks.is_empty() && self.trail.is_empty() {
                self.age = None;
                self.ending = None;
            }
        }
        let mut forks = Vec::new();
        for spark in &mut self.sparks {
            if spark.delay > 0.0 {
                spark.delay -= dt;
                continue;
            }
            spark.age += dt;
            spark.velocity.y += spark.gravity * dt;
            spark.velocity *= spark.drag.powf(dt);
            spark.at += spark.velocity * dt;
            if spark.fork && spark.age > spark.life * 0.45 {
                spark.fork = false;
                forks.push(*spark);
            }
        }
        for parent in forks {
            for _ in 0..3 {
                let angle = parent.velocity.angle() + self.between(-1.2, 1.2);
                let speed = parent.velocity.length() * self.between(0.4, 1.0) + 25.0;
                let life = self.between(0.1, 0.28);
                self.sparks.push(Spark {
                    at: parent.at,
                    velocity: Vec2::angled(angle) * speed,
                    age: 0.0,
                    life,
                    size: parent.size * 0.55,
                    tail: 0.025,
                    fork: false,
                    delay: 0.0,
                    ..parent
                });
            }
        }
        self.sparks.retain(|s| s.age < s.life);
        if self.sparks.len() > MOST {
            self.sparks.drain(..self.sparks.len() - MOST);
        }
    }

    /// 지금 뿜는 세기(1에서 멈춘 뒤 0까지)
    fn rate(&self) -> f32 {
        match self.ending {
            None => 1.0,
            Some((End::Done, t)) => (1.0 - t / STOP_DONE).max(0.0),
            Some((End::Cancel, t)) => (1.0 - t / STOP_CANCEL).max(0.0),
        }
    }

    fn spray(&mut self, path: &Path, head: f32, power: f32, fling: f32, scale: f32) {
        let s = head + self.between(-22.0, 6.0);
        let (at, out) = path.at(s);
        let along = vec2(-out.y, out.x);
        let pick = self.random();
        let mut spark = Spark {
            at: at + vec2(self.between(-2.0, 2.0), self.between(-2.0, 2.0)),
            velocity: Vec2::ZERO,
            age: 0.0,
            life: 0.3,
            size: 1.0,
            gravity: 120.0,
            drag: 0.2,
            tail: 0.018 + 0.04 * power,
            fork: false,
            delay: 0.0,
        };
        let (forward, outward);
        if pick < 0.06 {
            forward = self.between(20.0, 90.0) * fling;
            outward = self.between(4.0, 28.0) * fling;
            spark.life = self.between(0.15, 0.3);
        } else if pick < 0.2 {
            // 그림 안쪽으로 짧게 튄다
            forward = -self.between(40.0, 120.0) * fling;
            outward = -self.between(20.0, 55.0);
            spark.life = self.between(0.18, 0.38);
            spark.gravity = 30.0;
        } else if pick < 0.6 {
            // 천천히 떠 있다가 식는 불씨
            forward = -self.between(10.0, 45.0) * fling;
            outward = self.between(-5.0, 14.0);
            spark.life = self.between(0.4, TAIL) * (0.35 + 0.65 * power);
            spark.gravity = 14.0;
            spark.drag = 0.3;
            spark.tail = 0.09;
        } else {
            forward = -self.between(80.0, 320.0) * fling;
            outward = (self.between(2.0, 85.0) * self.random() + self.between(0.0, 10.0)) * fling;
            spark.life = self.between(0.22, 0.4 + 0.45 * power);
            spark.fork = self.random() < 0.04 * power;
        }
        let jitter = vec2(self.between(-16.0, 16.0), self.between(-16.0, 16.0));
        spark.velocity = (along * forward + out * outward + jitter) * scale;
        spark.size = self.between(0.4, 0.9 + 1.4 * power);
        self.sparks.push(spark);
    }

    fn cover(&mut self, path: &Path, head: f32, power: f32) {
        let s = head + self.between(-6.0, 3.0);
        let (at, out) = path.at(s);
        let along = vec2(-out.y, out.x);
        let velocity = along * -self.between(10.0, 60.0)
            + out * self.between(-14.0, 22.0)
            + vec2(self.between(-12.0, 12.0), self.between(-12.0, 12.0));
        let life = self.between(0.07, 0.17);
        let size = self.between(0.5, 0.9 + power);
        self.sparks.push(Spark {
            at,
            velocity,
            age: 0.0,
            life,
            size,
            gravity: 20.0,
            drag: 0.3,
            tail: 0.05,
            fork: false,
            delay: 0.0,
        });
    }

    fn burst(&mut self, path: &Path, scale: f32) {
        let fling = curve(&FLING, self.age.unwrap_or(6.0));
        for spark in &mut self.sparks {
            spark.gravity = 230.0;
            spark.drag = 0.1;
        }
        for _ in 0..360 {
            let s = self.between(0.0, path.length);
            let (at, out) = path.at(s);
            let along = vec2(-out.y, out.x);
            let speed = (40.0 + 400.0 * self.random().powf(2.2)) * fling * scale;
            let angle = self.between(0.15, 1.35);
            let back = -angle.cos() * speed;
            let mut side = angle.sin() * speed;
            if self.random() < 0.12 {
                side *= -0.3;
            }
            let jitter = vec2(self.between(-30.0, 30.0), self.between(-30.0, 30.0));
            let spark = Spark {
                at: at + vec2(self.between(-4.0, 4.0), self.between(-4.0, 4.0)),
                velocity: along * back + out * side + jitter,
                age: 0.0,
                life: self.between(0.45, 1.7),
                size: self.between(0.4, 2.0),
                gravity: 230.0,
                drag: 0.07,
                tail: 0.028,
                fork: self.random() < 0.14,
                delay: self.between(0.0, 0.22),
            };
            self.sparks.push(spark);
        }
        self.ending = Some((End::Done, 0.0));
        self.trail.clear();
    }

    fn paint(&mut self, ui: &egui::Ui, path: &Path) {
        let ctx = ui.ctx();
        // 큰 그림 칸 밖으로도 튀므로 창 전체를 쓰는 층에 그린다. 메뉴와 창은 이 위에 뜬다
        let layer = egui::LayerId::new(egui::Order::Background, egui::Id::unique("spark_ring"));
        let painter = egui::Painter::new(ctx.clone(), layer, ctx.content_rect());
        let dark = ui.visuals().dark_mode;
        let thick = if dark { 1.0 } else { LIGHT_THICK };
        let mut mesh = egui::Mesh::default();
        // 번지는 빛. 1을 넘는 밝기일수록 넓게 퍼진다
        let mut light = Vec::new();
        let rate = self.rate();
        if let Some(age) = self.age {
            let power = power(age);
            self.paint_trail(&mut mesh, &mut light, path, dark, power * rate);
        }
        // 발화점은 불티보다 먼저 그려 불티에 묻히게 한다
        if let Some(age) = self.age
            && rate > 0.0
        {
            let size = DOT.0 + (DOT.1 - DOT.0) * ease(age / GROW);
            let strength = (age / 0.3).min(1.0) * rate * (0.55 + 0.45 * power(age));
            let flicker = self.between(0.85, 1.0);
            for offset in [0.0, path.length / 2.0] {
                let (at, out) = path.at(self.head + offset);
                let along = vec2(-out.y, out.x);
                disc(&mut mesh, at, size * 2.4, color(0.6, strength * 0.35, dark));
                disc(
                    &mut mesh,
                    at,
                    size * 1.3,
                    color(1.0, strength * flicker, dark),
                );
                let half = along * size * 2.0;
                glow(
                    &mut light,
                    at - half,
                    at + half,
                    size * 3.0,
                    heat(1.0, strength),
                );
            }
        }
        for i in 0..self.sparks.len() {
            let spark = self.sparks[i];
            if spark.delay > 0.0 {
                continue;
            }
            let left = 1.0 - spark.age / spark.life;
            if left <= 0.0 {
                continue;
            }
            let flicker = if left < 0.4 {
                self.between(0.55, 1.0)
            } else {
                1.0
            };
            let alpha = (left * 1.6).min(1.0) * flicker;
            let width = spark.size * (0.35 + 0.65 * left);
            let tail = spark.at - spark.velocity * spark.tail;
            streak(
                &mut mesh,
                spark.at,
                tail,
                width * 1.25 * thick,
                color(left, alpha, dark),
            );
            glow(&mut light, spark.at, tail, width * 2.0, heat(left, alpha));
        }
        let room = path.rect.expand(BLOOM_ROOM).intersect(ctx.content_rect());
        if !light.is_empty() && room.is_positive() {
            let strength = if dark { BLOOM.0 } else { BLOOM.1 };
            // 번짐은 선명한 불티보다 먼저 깔아야 불티 아래에 놓인다
            crate::bloom::paint(&painter, room, path.rect, light, strength, dark);
        }
        painter.add(mesh);
    }

    fn paint_trail(
        &self,
        mesh: &mut egui::Mesh,
        light: &mut Vec<Vertex>,
        path: &Path,
        dark: bool,
        strength: f32,
    ) {
        if strength <= 0.0 {
            return;
        }
        let (boost, thick) = if dark {
            (1.0, 1.0)
        } else {
            (LIGHT_BOOST, LIGHT_THICK)
        };
        for offset in [0.0, path.length / 2.0] {
            let mut last: Option<(f32, f32)> = None;
            for &(head, age) in &self.trail {
                if let Some((from, from_age)) = last {
                    let left = 1.0 - (age + from_age) / 2.0 / TAIL;
                    // 발화점 바로 뒤는 옅게 시작해 밝은 덩어리가 생기지 않게 한다
                    let soft = (age / 0.14).min(1.0);
                    let core = color(left, 0.55 * boost * left * soft * strength, dark);
                    let shine = heat(left, 0.55 * left * soft * strength);
                    let pieces = ((head - from) / 8.0).ceil().clamp(1.0, 8.0) as usize;
                    for piece in 0..pieces {
                        let a = from + (head - from) * piece as f32 / pieces as f32;
                        let b = from + (head - from) * (piece + 1) as f32 / pieces as f32;
                        let (a, b) = (path.at(a + offset).0, path.at(b + offset).0);
                        ribbon(mesh, a, b, (1.0 + 2.0 * left) * thick, core);
                        glow(light, a, b, 1.5 + 4.0 * left, shine);
                    }
                }
                last = Some((head, age));
            }
        }
    }
}

/// 번지는 빛의 색. 막 튄 것은 1을 훌쩍 넘어 넓게 번지고, 식은 불씨는 조용히 남는다
fn heat(left: f32, alpha: f32) -> [f32; 4] {
    let ([r, g, b], power) = match left {
        h if h > 0.7 => ([1.0, 0.62, 0.2], 3.4),
        h if h > 0.45 => ([1.0, 0.45, 0.08], 2.4),
        h if h > 0.22 => ([0.95, 0.3, 0.04], 1.4),
        _ => ([0.7, 0.18, 0.02], 0.8),
    };
    let k = power * alpha.clamp(0.0, 1.0);
    [r * k, g * k, b * k, 1.0]
}

/// 번짐의 바탕이 되는 선 한 토막. 흐려지므로 모서리를 다듬지 않는다
fn glow(light: &mut Vec<Vertex>, from: Pos2, to: Pos2, width: f32, color: [f32; 4]) {
    let line = from - to;
    let dir = if line.length_sq() > 0.01 {
        line.normalized()
    } else {
        Vec2::X
    };
    let side = vec2(-dir.y, dir.x) * width / 2.0;
    let corner = |p: Pos2| Vertex {
        at: [p.x, p.y],
        color,
    };
    let [a, b, c, d] = [from + side, from - side, to - side, to + side].map(corner);
    light.extend([a, b, c, a, c, d]);
}

fn ease(x: f32) -> f32 {
    let x = x.clamp(0.0, 1.0);
    x * x * (3.0 - 2.0 * x)
}

/// 불티의 크기와 양(0.06에서 1까지)
fn power(age: f32) -> f32 {
    0.06 + 0.94 * ease(age / GROW)
}

/// 다섯 값을 부드럽게 잇는다(Catmull-Rom). 마지막 뒤에는 마지막 값
fn curve(values: &[f32; 5], time: f32) -> f32 {
    if time >= CURVE_STEP * 4.0 {
        return values[4];
    }
    let i = ((time / CURVE_STEP) as usize).min(3);
    let u = time / CURVE_STEP - i as f32;
    let (a, b, c, d) = (
        values[i.saturating_sub(1)],
        values[i],
        values[i + 1],
        values[(i + 2).min(4)],
    );
    let v = 0.5
        * (2.0 * b
            + (c - a) * u
            + (2.0 * a - 5.0 * b + 4.0 * c - d) * u * u
            + (3.0 * b - a - 3.0 * c + d) * u * u * u);
    v.max(0.0)
}

/// 식어 가는 색. `heat`는 1(막 튄 것)에서 0(식은 것)
fn color(heat: f32, alpha: f32, dark: bool) -> Color32 {
    let [r, g, b]: [u8; 3] = match (heat, dark) {
        (h, true) if h > 0.7 => [255, 238, 195],
        (h, true) if h > 0.45 => [255, 172, 62],
        (h, true) if h > 0.22 => [240, 105, 25],
        (_, true) => [180, 48, 12],
        (h, false) if h > 0.7 => [255, 150, 20],
        (h, false) if h > 0.45 => [238, 105, 10],
        (h, false) if h > 0.22 => [205, 70, 0],
        (_, false) => [150, 40, 0],
    };
    let a = alpha.clamp(0.0, 1.0);
    let part = |v: u8| (f32::from(v) * a).round() as u8;
    // 어두운 바탕에서는 빛을 더하고(알파 0), 밝은 바탕에서는 덮어야 보인다
    let cover = if dark { 0 } else { (255.0 * a).round() as u8 };
    Color32::from_rgba_premultiplied(part(r), part(g), part(b), cover)
}

/// 머리에서 꼬리로 가늘고 옅어지는 불티 하나. 가장자리는 투명하게 풀어 계단이 지지 않게 한다
fn streak(mesh: &mut egui::Mesh, head: Pos2, tail: Pos2, width: f32, color: Color32) {
    let line = head - tail;
    let dir = if line.length_sq() > 0.01 {
        line.normalized()
    } else {
        Vec2::X
    };
    // 옅어지는 폭까지 더해 눈에 보이는 굵기가 `width`가 되게 한다
    let half = width / 2.0 + 0.5;
    let side = vec2(-dir.y, dir.x) * half;
    let base = mesh.vertices.len() as u32;
    mesh.colored_vertex(head, color);
    mesh.colored_vertex(head + side, Color32::TRANSPARENT);
    mesh.colored_vertex(head + dir * half, Color32::TRANSPARENT);
    mesh.colored_vertex(head - side, Color32::TRANSPARENT);
    mesh.colored_vertex(tail, Color32::TRANSPARENT);
    for (a, b) in [(1, 2), (2, 3), (3, 4), (4, 1)] {
        mesh.add_triangle(base, base + a, base + b);
    }
}

/// 가운데가 진하고 양옆으로 옅어지는 띠 한 토막
fn ribbon(mesh: &mut egui::Mesh, from: Pos2, to: Pos2, width: f32, color: Color32) {
    let line = to - from;
    if line.length_sq() < 0.01 {
        return;
    }
    let dir = line.normalized();
    let side = vec2(-dir.y, dir.x) * width / 2.0;
    let base = mesh.vertices.len() as u32;
    for point in [from, to] {
        mesh.colored_vertex(point + side, Color32::TRANSPARENT);
        mesh.colored_vertex(point, color);
        mesh.colored_vertex(point - side, Color32::TRANSPARENT);
    }
    for i in [0, 1] {
        let a = base + i;
        mesh.add_triangle(a, a + 1, a + 4);
        mesh.add_triangle(a, a + 4, a + 3);
    }
}

/// 가장자리로 갈수록 옅어지는 둥근 점
fn disc(mesh: &mut egui::Mesh, center: Pos2, radius: f32, color: Color32) {
    const SIDES: u32 = 12;
    let base = mesh.vertices.len() as u32;
    mesh.colored_vertex(center, color);
    for i in 0..SIDES {
        let angle = i as f32 / SIDES as f32 * 2.0 * PI;
        mesh.colored_vertex(center + Vec2::angled(angle) * radius, Color32::TRANSPARENT);
    }
    for i in 0..SIDES {
        mesh.add_triangle(base, base + 1 + i, base + 1 + (i + 1) % SIDES);
    }
}

/// 둥근 사각형의 테두리. 위쪽 왼쪽에서 시계 방향으로 잰다
struct Path {
    rect: Rect,
    radius: f32,
    length: f32,
}

impl Path {
    fn new(rect: Rect, radius: f32) -> Path {
        let radius = radius.min(rect.width() / 2.0).min(rect.height() / 2.0);
        let length = 2.0 * (rect.width() + rect.height() - 4.0 * radius) + 2.0 * PI * radius;
        Path {
            rect,
            radius,
            length: length.max(1.0),
        }
    }

    /// 거리 `s`의 점과 바깥쪽 방향
    fn at(&self, s: f32) -> (Pos2, Vec2) {
        let Path {
            rect, radius: r, ..
        } = *self;
        let mut s = s.rem_euclid(self.length);
        let (wide, tall) = (rect.width() - 2.0 * r, rect.height() - 2.0 * r);
        let arc = FRAC_PI_2 * r;
        let corner = |center: Pos2, from: f32, along: f32| {
            let out = Vec2::angled(from + along / r.max(0.001));
            (center + out * r, out)
        };
        if s <= wide {
            return (pos2(rect.left() + r + s, rect.top()), vec2(0.0, -1.0));
        }
        s -= wide;
        if s <= arc {
            return corner(pos2(rect.right() - r, rect.top() + r), -FRAC_PI_2, s);
        }
        s -= arc;
        if s <= tall {
            return (pos2(rect.right(), rect.top() + r + s), vec2(1.0, 0.0));
        }
        s -= tall;
        if s <= arc {
            return corner(pos2(rect.right() - r, rect.bottom() - r), 0.0, s);
        }
        s -= arc;
        if s <= wide {
            return (pos2(rect.right() - r - s, rect.bottom()), vec2(0.0, 1.0));
        }
        s -= wide;
        if s <= arc {
            return corner(pos2(rect.left() + r, rect.bottom() - r), FRAC_PI_2, s);
        }
        s -= arc;
        if s <= tall {
            return (pos2(rect.left(), rect.bottom() - r - s), vec2(-1.0, 0.0));
        }
        corner(pos2(rect.left() + r, rect.top() + r), PI, s - tall)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_border_is_walked_clockwise_and_closes() {
        let path = Path::new(
            Rect::from_min_size(pos2(10.0, 20.0), vec2(200.0, 100.0)),
            10.0,
        );
        let (start, out) = path.at(0.0);
        assert_eq!((start, out), (pos2(20.0, 20.0), vec2(0.0, -1.0)));
        assert!(path.at(1.0).0.x > start.x);
        assert!(path.at(path.length).0.distance(start) < 0.01);
    }

    #[test]
    fn the_speed_curve_passes_through_the_chosen_values() {
        for (i, value) in ROTATE.iter().enumerate() {
            assert!((curve(&ROTATE, i as f32 * CURVE_STEP) - value).abs() < 0.01);
        }
        assert_eq!(curve(&ROTATE, 60.0), ROTATE[4]);
    }
}
