//! Debug builds only: input events from `WPDF_SCRIPT`, to try the window without a person
//! (e.g. in a virtual compositor). Steps split by `;`:
//! `wait N` (frames), `move X Y`, `click X Y`, `ctrlclick X Y`, `scroll DY`, `type TEXT`, `key NAME` (`Tab`, `Shift+Tab`,
//! `Enter`, `Escape`, `Space`, `Ctrl+F`, …).

use std::collections::VecDeque;
use std::sync::Mutex;

use egui::{Event, Key, Modifiers, PointerButton, pos2};

static STEPS: Mutex<Option<VecDeque<String>>> = Mutex::new(None);
static WAIT: Mutex<u32> = Mutex::new(0);

fn key(name: &str) -> Option<(Modifiers, Key)> {
    let mut m = Modifiers::NONE;
    let mut k = name;
    while let Some((a, b)) = k.split_once('+') {
        match a {
            "Ctrl" => m |= Modifiers::COMMAND,
            "Shift" => m |= Modifiers::SHIFT,
            "Alt" => m |= Modifiers::ALT,
            _ => {}
        }
        k = b;
    }
    Some((m, Key::from_name(k)?))
}

pub fn feed(ctx: &egui::Context, raw: &mut egui::RawInput) {
    let mut steps = STEPS.lock().unwrap();
    if steps.is_none() {
        let s = std::env::var("WPDF_SCRIPT").unwrap_or_default();
        *steps = Some(
            s.split(';')
                .map(|x| x.trim().to_string())
                .filter(|x| !x.is_empty())
                .collect(),
        );
    }
    let q = steps.as_mut().unwrap();
    if q.is_empty() {
        return;
    }
    ctx.request_repaint();
    let mut wait = WAIT.lock().unwrap();
    if *wait > 0 {
        *wait -= 1;
        return;
    }
    // modifiers of the last step are let go
    raw.events.push(Event::ModifiersChanged(Modifiers::NONE));
    let step = q.pop_front().unwrap();
    let (cmd, arg) = step.split_once(' ').unwrap_or((&step, ""));
    let nums: Vec<f32> = arg
        .split_whitespace()
        .filter_map(|n| n.parse().ok())
        .collect();
    match cmd {
        "wait" => *wait = nums.first().copied().unwrap_or(10.0) as u32,
        "move" => raw.events.push(Event::PointerMoved(pos2(nums[0], nums[1]))),
        "click" | "ctrlclick" => {
            let p = pos2(nums[0], nums[1]);
            let modifiers = if cmd == "ctrlclick" {
                Modifiers::COMMAND
            } else {
                Modifiers::NONE
            };
            raw.events.push(Event::ModifiersChanged(modifiers));
            raw.events.push(Event::PointerMoved(p));
            for pressed in [true, false] {
                raw.events.push(Event::PointerButton {
                    pos: p,
                    button: PointerButton::Primary,
                    pressed,
                    modifiers,
                });
            }
            *wait = 2;
        }
        "type" => raw.events.push(Event::Text(arg.to_string())),
        "key" => {
            if let Some((m, k)) = key(arg) {
                raw.events.push(Event::ModifiersChanged(m));
                for pressed in [true, false] {
                    raw.events.push(Event::Key {
                        key: k,
                        physical_key: None,
                        pressed,
                        repeat: false,
                        modifiers: m,
                    });
                }
                *wait = 2;
            }
        }
        "scroll" => raw.events.push(Event::MouseWheel {
            unit: egui::MouseWheelUnit::Point,
            delta: egui::vec2(0.0, -nums[0]),
            phase: egui::TouchPhase::Move,
            modifiers: Modifiers::NONE,
            source: egui::MouseWheelSource::Wheel,
        }),
        _ => eprintln!("script: {step}?"),
    }
}
