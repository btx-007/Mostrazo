//! Background work. The window says what it wants *now*, most urgent first; anything asked for
//! earlier and not started yet is forgotten. So holding an arrow key down never builds a backlog.

use crate::decode::{self, Decoded};
use std::{
    collections::{HashSet, VecDeque},
    path::Path,
    sync::{Arc, Condvar, Mutex, OnceLock, mpsc},
    time::SystemTime,
};

pub type File = Arc<Path>;
/// A file and the size in pixels it has to fit into.
pub type Job = (File, [u32; 2]);

pub struct Entry {
    pub path: File,
    pub modified: Option<SystemTime>,
}

pub enum Event {
    Image(Job, Result<Decoded, String>),
    Thumb(Job, Result<Decoded, String>),
    /// The images of the folder, in display order.
    Folder(Vec<Entry>),
}

#[derive(Default)]
struct Queues {
    images: VecDeque<Job>,
    thumbs: VecDeque<Job>,
    /// Being worked on, or finished but not yet seen by the window. (is a thumbnail, job)
    busy: HashSet<(bool, Job)>,
}

#[derive(Default)]
struct Shared {
    queues: Mutex<Queues>,
    wake: Condvar,
    ctx: OnceLock<egui::Context>,
    /// Gets a copy of the first image, see splash.rs.
    first: Mutex<Option<mpsc::Sender<egui::ColorImage>>>,
}

pub struct Loader {
    shared: Arc<Shared>,
    sender: mpsc::Sender<Event>,
    events: mpsc::Receiver<Event>,
}

impl Loader {
    pub fn start() -> Self {
        let (sender, events) = mpsc::channel();
        let loader = Self { shared: Arc::default(), sender, events };
        let cores = std::thread::available_parallelism().map_or(4, |n| n.get());
        // Own threads for the big images, so that thumbnails can never delay them.
        for _ in 0..2 {
            loader.worker(false);
        }
        for _ in 0..(cores / 2).clamp(2, 8) {
            loader.worker(true);
        }
        loader
    }

    /// Finished work wakes up this window from now on.
    pub fn attach(&self, ctx: &egui::Context) {
        let _ = self.shared.ctx.set(ctx.clone());
    }

    /// Delivers a copy of the first decoded image. To be called before `want`.
    pub fn first_image(&self) -> mpsc::Receiver<egui::ColorImage> {
        let (sender, receiver) = mpsc::channel();
        *self.shared.first.lock().unwrap() = Some(sender);
        receiver
    }

    pub fn want(&self, images: Vec<Job>, thumbs: Vec<Job>) {
        let mut q = self.shared.queues.lock().unwrap();
        q.images = images.into();
        q.thumbs = thumbs.into();
        if !(q.images.is_empty() && q.thumbs.is_empty()) {
            self.shared.wake.notify_all();
        }
    }

    /// The next finished piece of work, if any.
    pub fn poll(&self) -> Option<Event> {
        let event = self.events.try_recv().ok()?;
        let done = match &event {
            Event::Image(job, _) => (false, job.clone()),
            Event::Thumb(job, _) => (true, job.clone()),
            Event::Folder(_) => return Some(event),
        };
        self.shared.queues.lock().unwrap().busy.remove(&done);
        Some(event)
    }

    pub fn list_folder(&self, folder: &Path) {
        let (folder, sender, shared) = (folder.to_owned(), self.sender.clone(), self.shared.clone());
        std::thread::spawn(move || {
            let _ = sender.send(Event::Folder(list(&folder)));
            shared.repaint();
        });
    }

    fn worker(&self, thumbs: bool) {
        let (shared, sender) = (self.shared.clone(), self.sender.clone());
        std::thread::spawn(move || {
            loop {
                let job = shared.next(thumbs);
                let result = decode::decode_safely(&job.0, job.1);
                if !thumbs
                    && let Some(first) = shared.first.lock().unwrap().take()
                    && let Ok(decoded) = &result
                {
                    let _ = first.send(decoded.image.clone());
                }
                let event = if thumbs { Event::Thumb } else { Event::Image }(job, result);
                if sender.send(event).is_err() {
                    return;
                }
                shared.repaint();
            }
        });
    }
}

impl Shared {
    fn repaint(&self) {
        if let Some(ctx) = self.ctx.get() {
            ctx.request_repaint();
        }
    }

    fn next(&self, thumbs: bool) -> Job {
        let mut guard = self.queues.lock().unwrap();
        loop {
            let q = &mut *guard;
            let list = if thumbs { &mut q.thumbs } else { &mut q.images };
            while let Some(job) = list.pop_front() {
                if q.busy.insert((thumbs, job.clone())) {
                    return job;
                }
            }
            guard = self.wake.wait(guard).unwrap();
        }
    }
}

fn list(folder: &Path) -> Vec<Entry> {
    let mut entries: Vec<(String, Entry)> = std::fs::read_dir(folder)
        .into_iter()
        .flatten()
        .flatten()
        .filter(|e| decode::is_supported(Path::new(&e.file_name())))
        .filter(|e| !e.file_type().is_ok_and(|t| t.is_dir()))
        .map(|e| {
            let modified = e.metadata().and_then(|m| m.modified()).ok();
            let name = e.file_name().to_string_lossy().to_lowercase();
            (name, Entry { path: e.path().into(), modified })
        })
        .collect();
    // img2 before img10, like Explorer
    entries.sort_by(|a, b| natord::compare(&a.0, &b.0));
    entries.into_iter().map(|e| e.1).collect()
}
