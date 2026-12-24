//! A window that is there at once and stays until the watch is cancelled, or until `bezel-window` says more.
//! `{"ready": false}` before a game starts holds its window back until `{"ready": true}`.

use std::{
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
        mpsc::{Receiver, RecvTimeoutError, Sender, channel},
    },
    thread,
    time::Duration,
};

use serde_json::json;

use super::controls::{Controls, lock};
use crate::{BezelEnd, BezelEvent, BezelWatch, BezelWindow, Cancel, Error, Picture, Rect, Result};

enum News {
    Event(BezelEvent),
    End(BezelEnd),
}

pub struct FakeBezelWindow {
    controls: Arc<Controls>,
    /// To the watch in progress.
    news: Arc<Mutex<Option<Sender<News>>>>,
    is_held_back: Arc<AtomicBool>,
}

impl FakeBezelWindow {
    pub fn new(controls: &Arc<Controls>) -> Self {
        let news: Arc<Mutex<Option<Sender<News>>>> = Arc::default();
        let to_watch = news.clone();
        let is_held_back = Arc::new(AtomicBool::new(false));
        let hold_back = is_held_back.clone();
        let example = json!({"end": "gone", "active": false,
            "drawn": {"x": 240, "y": 0, "w": 1440, "h": 1080}, "size": {"x": 0, "y": 0, "w": 1920, "h": 1080}});
        controls.on("bezel-window", example, move |body| {
            if let Some(is_ready) = body["ready"].as_bool() {
                hold_back.store(!is_ready, Ordering::SeqCst);
                return Ok(());
            }
            let rect = |name: &str| serde_json::from_value::<Rect>(body[name].clone()).ok();
            let news = match (body["end"].as_str(), body["active"].as_bool(), rect("drawn")) {
                (Some("gone"), ..) => News::End(BezelEnd::WindowGone),
                (Some("several"), ..) => News::End(BezelEnd::SeveralWindows),
                (Some("timeout"), ..) => News::End(BezelEnd::TimedOut),
                (_, _, Some(drawn)) => {
                    let size = rect("size").unwrap_or(Rect { x: 0, y: 0, w: 1920, h: 1080 });
                    News::Event(BezelEvent::Sample(picture(size, drawn)))
                }
                (_, Some(is_active), _) => News::Event(BezelEvent::Focus(is_active)),
                _ => return Err(Error::other("one of: end (gone, several, timeout), active, drawn, ready")),
            };
            // Without a watch there is nobody to tell, as on a real PC.
            if let Some(watch) = &*lock(&to_watch) {
                let _ = watch.send(news);
            }
            Ok(())
        });
        Self { controls: controls.clone(), news, is_held_back }
    }
}

/// Black, but for a grey rectangle.
fn picture(size: Rect, drawn: Rect) -> Picture {
    let is_in = |at: u32, start: i32, length: u32| {
        (i64::from(start)..i64::from(start) + i64::from(length)).contains(&at.into())
    };
    let mut rgb = Vec::new();
    for y in 0..size.h {
        for x in 0..size.w {
            rgb.extend([if is_in(x, drawn.x, drawn.w) && is_in(y, drawn.y, drawn.h) { 90 } else { 0 }; 3]);
        }
    }
    Picture { width: size.w, height: size.h, rgb }
}

impl BezelWindow for FakeBezelWindow {
    fn watch(
        &self,
        watch: &BezelWatch,
        cancel: &Cancel,
        report: &mut dyn FnMut(BezelEvent),
    ) -> Result<BezelEnd> {
        self.controls.act("bezel_window", format!("watch {}", watch.classes.join(" ")))?;
        let (sender, news): (_, Receiver<News>) = channel();
        *lock(&self.news) = Some(sender);
        while self.is_held_back.load(Ordering::SeqCst) {
            if cancel.is_cancelled() {
                return Ok(BezelEnd::Cancelled);
            }
            thread::sleep(Duration::from_millis(5));
        }
        report(BezelEvent::Ready);
        while !cancel.is_cancelled() {
            match news.recv_timeout(Duration::from_millis(20)) {
                Ok(News::Event(event)) => report(event),
                Ok(News::End(end)) => return Ok(end),
                Err(RecvTimeoutError::Timeout) => {}
                // Another watch took its place.
                Err(RecvTimeoutError::Disconnected) => break,
            }
        }
        Ok(BezelEnd::Cancelled)
    }
}
