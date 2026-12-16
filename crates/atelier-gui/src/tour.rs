//! 개발용 화면 시험. `--features tour`로 빌드하고 `--tour 폴더`로 실행할 때만 동작한다.
//! 실사용 빌드에는 들어가지 않는다.
//!
//! 폴더의 `commands.txt`에 한 줄씩 덧붙이면 차례로 실행한다.
//!   click x y | rclick x y | dclick x y | move x y | type 글 | key enter|escape|tab|backspace|home|end|pageup|pagedown|0~5|z|ctrl+a|ctrl+s|ctrl+z|ctrl+enter
//!   scroll x y 양 | wait 밀리초 | idle | shot 이름 | close
//! 좌표는 `shot`으로 저장한 그림의 픽셀과 같다. 처리한 줄 수는 `done.txt`에 남는다.

use eframe::egui;
use std::collections::VecDeque;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

enum Step {
    Events(Vec<egui::Event>),
    Wait(Duration),
    Idle,
    Shot(String),
    Close,
    Fake(PathBuf),
    /// 파일을 그 위치로 끌어온 상태 / 놓기
    Drag(egui::Pos2, PathBuf, bool),
    /// 한 줄이 끝남
    Done,
}

pub struct Tour {
    folder: PathBuf,
    read: usize,
    done: usize,
    steps: VecDeque<Step>,
    resume_at: Instant,
    saving: Arc<AtomicBool>,
    dragging: Option<PathBuf>,
    /// 끌어다 놓기 시험에서 쓰는 마우스 위치
    pub cursor: Option<egui::Pos2>,
}

#[derive(Debug)]
struct TourFile(PathBuf);

impl egui::DroppedFile for TourFile {
    fn path(&self) -> &std::path::Path {
        &self.0
    }

    fn bytes(&self) -> Result<Vec<u8>, String> {
        std::fs::read(&self.0).map_err(|e| e.to_string())
    }
}

fn pointer(pos: egui::Pos2, button: egui::PointerButton) -> Vec<Step> {
    let press = |pressed| egui::Event::PointerButton {
        pos,
        button,
        pressed,
        modifiers: egui::Modifiers::NONE,
    };
    vec![
        Step::Events(vec![egui::Event::PointerMoved(pos)]),
        Step::Wait(Duration::from_millis(60)),
        Step::Events(vec![press(true)]),
        Step::Wait(Duration::from_millis(40)),
        Step::Events(vec![press(false)]),
    ]
}

fn key(name: &str) -> Vec<Step> {
    let (modifiers, name) = match name.strip_prefix("ctrl+") {
        Some(rest) => (
            egui::Modifiers {
                ctrl: true,
                command: true,
                ..egui::Modifiers::NONE
            },
            rest,
        ),
        None => (egui::Modifiers::NONE, name),
    };
    let key = match name {
        "enter" => egui::Key::Enter,
        "escape" => egui::Key::Escape,
        "tab" => egui::Key::Tab,
        "backspace" => egui::Key::Backspace,
        "down" => egui::Key::ArrowDown,
        "up" => egui::Key::ArrowUp,
        "pagedown" => egui::Key::PageDown,
        "pageup" => egui::Key::PageUp,
        "home" => egui::Key::Home,
        "end" => egui::Key::End,
        "0" => egui::Key::Num0,
        "1" => egui::Key::Num1,
        "2" => egui::Key::Num2,
        "3" => egui::Key::Num3,
        "4" => egui::Key::Num4,
        "5" => egui::Key::Num5,
        "z" => egui::Key::Z,
        "a" => egui::Key::A,
        "n" => egui::Key::N,
        "comma" => egui::Key::Comma,
        "s" => egui::Key::S,
        "d" => egui::Key::D,
        "w" => egui::Key::W,
        "left" => egui::Key::ArrowLeft,
        "right" => egui::Key::ArrowRight,
        "delete" => egui::Key::Delete,
        "space" => egui::Key::Space,
        _ => return Vec::new(),
    };
    let event = |pressed| egui::Event::Key {
        key,
        physical_key: None,
        pressed,
        repeat: false,
        modifiers,
    };
    vec![
        Step::Events(vec![event(true)]),
        Step::Wait(Duration::from_millis(40)),
        Step::Events(vec![event(false)]),
    ]
}

fn parse(line: &str) -> Vec<Step> {
    let (command, rest) = line.split_once(' ').unwrap_or((line, ""));
    let numbers: Vec<f32> = rest
        .split_whitespace()
        .filter_map(|n| n.parse().ok())
        .collect();
    let at = || {
        egui::pos2(
            numbers.first().copied().unwrap_or(0.0),
            numbers.get(1).copied().unwrap_or(0.0),
        )
    };
    match command {
        "click" => pointer(at(), egui::PointerButton::Primary),
        "rclick" => pointer(at(), egui::PointerButton::Secondary),
        "dclick" => {
            let mut steps = pointer(at(), egui::PointerButton::Primary);
            // 두 번 누르기로 알아보게 둘째 클릭은 쉬지 않고 잇는다
            let button = |pressed| egui::Event::PointerButton {
                pos: at(),
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: egui::Modifiers::NONE,
            };
            steps.push(Step::Events(vec![button(true)]));
            steps.push(Step::Events(vec![button(false)]));
            steps
        }
        "move" => vec![Step::Events(vec![egui::Event::PointerMoved(at())])],
        // press x y: 왼쪽 단추를 누른 채 둔다
        "press" => vec![
            Step::Events(vec![egui::Event::PointerMoved(at())]),
            Step::Wait(Duration::from_millis(60)),
            Step::Events(vec![egui::Event::PointerButton {
                pos: at(),
                button: egui::PointerButton::Primary,
                pressed: true,
                modifiers: egui::Modifiers::NONE,
            }]),
        ],
        // release x y: 누르고 있던 왼쪽 단추를 뗀다
        "release" => vec![Step::Events(vec![egui::Event::PointerButton {
            pos: at(),
            button: egui::PointerButton::Primary,
            pressed: false,
            modifiers: egui::Modifiers::NONE,
        }])],
        // drag x y x2 y2
        "drag" => {
            let from = at();
            let to = egui::pos2(
                numbers.get(2).copied().unwrap_or(from.x),
                numbers.get(3).copied().unwrap_or(from.y),
            );
            let button = |pos, pressed| egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: egui::Modifiers::NONE,
            };
            let pause = || Step::Wait(Duration::from_millis(60));
            let mut steps = vec![
                Step::Events(vec![egui::Event::PointerMoved(from)]),
                pause(),
                Step::Events(vec![button(from, true)]),
                pause(),
            ];
            for part in 1..=6u8 {
                steps.push(Step::Events(vec![egui::Event::PointerMoved(
                    from + (to - from) * (f32::from(part) / 6.0),
                )]));
                steps.push(pause());
            }
            steps.push(Step::Events(vec![button(to, false)]));
            steps
        }
        "scroll" => vec![
            Step::Events(vec![egui::Event::PointerMoved(at())]),
            Step::Events(vec![egui::Event::MouseWheel {
                unit: egui::MouseWheelUnit::Point,
                delta: egui::vec2(0.0, numbers.get(2).copied().unwrap_or(0.0)),
                phase: egui::TouchPhase::Move,
                source: egui::MouseWheelSource::Unknown,
                modifiers: egui::Modifiers::NONE,
            }]),
        ],
        "type" => vec![Step::Events(vec![egui::Event::Text(rest.to_owned())])],
        "key" => key(rest),
        // paste 경로: 클립보드에서 그림을 붙여넣은 것처럼 한다(사용자의 클립보드는 바꾸지 않는다)
        "paste" => image::open(rest.trim()).map_or_else(
            |_| Vec::new(),
            |picture| {
                let rgba = picture.to_rgba8();
                let size = [rgba.width() as usize, rgba.height() as usize];
                let image = egui::ColorImage::from_rgba_unmultiplied(size, rgba.as_raw());
                vec![Step::Events(vec![egui::Event::PasteImage(Arc::new(image))])]
            },
        ),
        "wait" => vec![Step::Wait(Duration::from_millis(
            numbers.first().copied().unwrap_or(500.0) as u64,
        ))],
        "idle" => vec![Step::Idle],
        "shot" => vec![Step::Shot(rest.trim().to_owned())],
        "close" => vec![Step::Close],
        "gen" => vec![Step::Fake(PathBuf::from(rest.trim()))],
        // hover x y 경로 | drop x y 경로
        "hover" | "drop" => {
            let path = rest.splitn(3, ' ').nth(2).unwrap_or_default();
            vec![Step::Drag(at(), PathBuf::from(path), command == "drop")]
        }
        _ => Vec::new(),
    }
}

impl Tour {
    pub fn new(folder: PathBuf, ctx: egui::Context) -> Tour {
        let _ = std::fs::create_dir_all(&folder);
        // 화면이 쉬고 있어도 명령을 읽도록 계속 깨운다
        std::thread::spawn(move || {
            loop {
                std::thread::sleep(Duration::from_millis(40));
                ctx.request_repaint();
            }
        });
        Tour {
            folder,
            read: 0,
            done: 0,
            steps: VecDeque::new(),
            resume_at: Instant::now(),
            saving: Arc::default(),
            dragging: None,
            cursor: None,
        }
    }

    fn load_commands(&mut self) {
        let Ok(text) = std::fs::read_to_string(self.folder.join("commands.txt")) else {
            return;
        };
        // 줄바꿈까지 쓴 줄만 읽는다
        let complete = &text[..text.rfind('\n').map_or(0, |i| i + 1)];
        for line in complete.lines().skip(self.read) {
            self.read += 1;
            self.steps.extend(parse(line.trim_end_matches('\r')));
            self.steps.push_back(Step::Done);
        }
    }

    fn shot(&self, ctx: &egui::Context, name: &str) {
        let path = self.folder.join(format!("{name}.png"));
        let size = ctx.content_rect().size();
        let saving = self.saving.clone();
        saving.store(true, Ordering::SeqCst);
        let repaint = ctx.clone();
        ctx.request_screenshot(move |image| {
            let pixels: Vec<u8> = image.pixels.iter().flat_map(|c| c.to_array()).collect();
            if let Some(buffer) =
                image::RgbaImage::from_raw(image.width() as u32, image.height() as u32, pixels)
            {
                // ATELIER_NATIVE가 있으면 물리 픽셀 그대로 저장한다(배율 때문에 생기는 1픽셀 틈을 보려면 필요)
                if std::env::var_os("ATELIER_NATIVE").is_some() {
                    let _ = buffer.save(path);
                    saving.store(false, Ordering::SeqCst);
                    repaint.request_repaint();
                    return;
                }
                let small = image::imageops::resize(
                    &buffer,
                    size.x.round() as u32,
                    size.y.round() as u32,
                    image::imageops::FilterType::Triangle,
                );
                let _ = small.save(path);
            }
            saving.store(false, Ordering::SeqCst);
            repaint.request_repaint();
        });
    }

    /// 화면을 그리기 전에 한 번. `busy`는 생성이나 분석이 진행 중인지.
    pub fn drive(&mut self, ctx: &egui::Context, input: &mut egui::RawInput, busy: bool) {
        // 시험 중에는 실제 마우스와 키보드가 섞이지 않게 버린다
        input
            .events
            .retain(|e| matches!(e, egui::Event::WindowFocused(_)));
        input.hovered_files.clear();
        input.dropped_files.clear();
        if let Some(path) = &self.dragging {
            input.hovered_files.push(egui::HoveredFile {
                path: Some(path.clone()),
                ..Default::default()
            });
        }
        self.load_commands();
        if Instant::now() < self.resume_at || self.saving.load(Ordering::SeqCst) {
            return;
        }
        loop {
            match self.steps.pop_front() {
                Some(Step::Fake(path)) => {
                    ctx.data_mut(|d| d.insert_temp(egui::Id::unique("fake_generation"), path));
                }
                Some(Step::Done) => {
                    self.done += 1;
                    let _ = std::fs::write(self.folder.join("done.txt"), self.done.to_string());
                }
                Some(Step::Events(events)) => {
                    input.focused = true;
                    input.events.extend(events);
                    // 한 화면에 한 묶음만 넣는다
                    self.resume_at = Instant::now() + Duration::from_millis(60);
                    return;
                }
                Some(Step::Wait(time)) => {
                    self.resume_at = Instant::now() + time;
                    return;
                }
                Some(Step::Idle) => {
                    if busy {
                        self.steps.push_front(Step::Idle);
                        self.resume_at = Instant::now() + Duration::from_millis(300);
                        return;
                    }
                }
                Some(Step::Shot(name)) => {
                    self.shot(ctx, &name);
                    return;
                }
                Some(Step::Close) => ctx.send_viewport_cmd(egui::ViewportCommand::Close),
                Some(Step::Drag(at, path, release)) => {
                    self.cursor = Some(at);
                    if release {
                        self.dragging = None;
                        input.hovered_files.clear();
                        input.dropped_files.push(Arc::new(TourFile(path)));
                    } else {
                        self.dragging = Some(path.clone());
                        input.hovered_files.push(egui::HoveredFile {
                            path: Some(path),
                            ..Default::default()
                        });
                    }
                    self.resume_at = Instant::now() + Duration::from_millis(200);
                    return;
                }
                None => return,
            }
        }
    }
}
