//! Downloads asked for by the browser extension (`extension/`). No egui.
//!
//! The browser starts this executable in host mode (`session::chrome::host`). When the
//! extension's first message is one of the requests below, the host itself finds the video and
//! saves it to the Downloads folder with the same engine as the app, and reports to the
//! extension's popup. No window opens, the app need not be running, and nothing is logged.
//! Sessions are not used: a video that needs sign-in is downloaded in the app. See
//! `docs/reference/browser-extension.md`.
use crate::{
    engine::{self, CompletedDownload, EngineError, Event, Format, Link, MediaIdentity, Video},
    session::{
        SessionCookies,
        chrome::framing::{self, FrameError},
    },
};
use serde::{Deserialize, Serialize};
use std::{
    io::{Read, Write},
    path::PathBuf,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc::{self, Receiver, RecvTimeoutError, Sender},
    },
    time::{Duration, Instant},
};

/// The protocol version in `inspect` (`extension/download.js`); a different one is refused.
pub const PROTOCOL: u32 = 1;

/// A busy host says so this often, which also keeps the extension's background page awake.
const HEARTBEAT: Duration = Duration::from_secs(5);
/// How long a stopped helper gets to end before the host exits.
const STOP_WAIT: Duration = Duration::from_secs(5);
/// The most videos of one page and qualities of one video the popup is offered.
const MAX_VIDEOS: usize = 25;
const MAX_QUALITIES: usize = 12;
const MAX_TITLE: usize = 200;

const EXIT_PROTOCOL_ERROR: i32 = 1;

/// From the extension. Paths never come from it: `show` and `play` act on the file this host
/// saved.
#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
pub enum Request {
    /// Find the video on this page.
    Inspect {
        protocol: u32,
        url: String,
    },
    /// Save one of the videos `found` listed, in one of its listed qualities.
    Download {
        video: usize,
        quality: usize,
    },
    // Written with braces so that unknown fields are refused in these too.
    Cancel {},
    /// Show the saved file in its folder.
    Show {},
    /// Open the saved file in the system's player.
    Play {},
}

/// To the extension.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Reply {
    Found {
        videos: Vec<Found>,
    },
    /// Still looking; nothing new to show.
    Working,
    /// `fraction` is from 0 to 1.
    Progress {
        fraction: f32,
        detail: String,
    },
    /// Downloaded; combining video and sound.
    Finishing,
    Saved {
        name: String,
        folder: String,
    },
    Failed {
        message: String,
    },
    Cancelled,
}

/// One video as the popup shows it. `qualities` are labels, best first.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Found {
    pub title: String,
    pub creator: String,
    pub duration: String,
    pub site: String,
    pub qualities: Vec<String>,
}

/// Runs one download and sends its events: [`engine::download`], or a test's stand-in.
pub type Download =
    fn(MediaIdentity, Format, PathBuf, Option<SessionCookies>, Sender<Event>, Arc<AtomicBool>);

/// What does the work: the real engine, or a test's stand-ins.
#[derive(Clone, Copy)]
pub struct Engine {
    pub ready: fn() -> bool,
    pub inspect: fn(Link, Option<SessionCookies>, Sender<Event>, Arc<AtomicBool>),
    pub download: Download,
    /// Notes a saved file in the recent-downloads list, when the person keeps one.
    pub record: fn(&CompletedDownload, &str),
}

impl Engine {
    fn real() -> Self {
        Self {
            ready: crate::tools::ready,
            inspect: engine::inspect,
            download: engine::download,
            record,
        }
    }
}

fn record(done: &CompletedDownload, title: &str) {
    if !crate::dev::Settings::load().download_history {
        return;
    }
    if let Some(file) = crate::history::path() {
        let entry = crate::history::Entry::new(done.path.clone(), title, done.media.source.into());
        let _ = crate::history::record(&file, entry);
    }
}

pub enum Input {
    Request(Request),
    /// The browser closed the port.
    Closed,
    /// Not one of the requests: the host stops.
    Invalid,
    /// From the operation with this number; older ones are ignored.
    Engine(u64, Box<Event>),
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum State {
    Idle,
    Inspecting,
    Downloading(usize),
}

/// One popup's conversation with the host.
pub struct Session<W: Write> {
    output: W,
    engine: Engine,
    events: Sender<Input>,
    folder: Option<PathBuf>,
    state: State,
    operation: u64,
    cancel: Arc<AtomicBool>,
    videos: Vec<Video>,
    /// For each video, the formats behind the qualities the popup was offered.
    offers: Vec<Vec<usize>>,
    saved: Option<PathBuf>,
    last_reply: Instant,
    /// The browser no longer reads: stop.
    broken: bool,
}

/// The formats offered for `video`: its videos, one per resolution, best first. A source with
/// no video format (sound only) offers what it has.
fn offer(video: &Video) -> Vec<usize> {
    let mut seen = Vec::new();
    let mut offered: Vec<usize> = video
        .formats
        .iter()
        .enumerate()
        .filter(|(_, format)| format.video())
        .filter(|(_, format)| {
            let quality = format.quality();
            let new = !seen.contains(&quality);
            seen.push(quality);
            new
        })
        .map(|(index, _)| index)
        .collect();
    if offered.is_empty() {
        offered = (0..video.formats.len()).collect();
    }
    offered.truncate(MAX_QUALITIES);
    offered
}

fn quality_label(format: &Format, best: bool) -> String {
    let mut label = if best {
        format!("Best quality · {}", format.quality())
    } else {
        format.quality()
    };
    let size = format.size();
    if size != "Size unknown" {
        label.push_str(" · ");
        label.push_str(&size);
    }
    label
}

fn shorten(text: &str) -> String {
    let text = text.trim();
    if text.chars().count() > MAX_TITLE {
        let mut short: String = text.chars().take(MAX_TITLE).collect();
        short.push('…');
        short
    } else {
        text.to_owned()
    }
}

/// The message for the popup. The app's own messages point at controls the popup does not
/// have, so sign-in errors get their own.
fn explain(error: &EngineError) -> String {
    match error {
        EngineError::SignInNeeded(source) | EngineError::ExpiredSession(source)
            if *source != engine::Source::Other =>
        {
            format!(
                "{} asks you to sign in for this video. Open the stream-dlp app and download it there.",
                source.label()
            )
        }
        error => error.user_message(),
    }
}

impl<W: Write> Session<W> {
    pub fn new(output: W, engine: Engine, events: Sender<Input>, folder: Option<PathBuf>) -> Self {
        Self {
            output,
            engine,
            events,
            folder,
            state: State::Idle,
            operation: 0,
            cancel: Arc::default(),
            videos: Vec::new(),
            offers: Vec::new(),
            saved: None,
            last_reply: Instant::now(),
            broken: false,
        }
    }

    fn reply(&mut self, reply: Reply) {
        self.last_reply = Instant::now();
        self.broken |= framing::write_message(&mut self.output, &reply).is_err();
    }

    fn fail(&mut self, message: impl Into<String>) {
        self.reply(Reply::Failed {
            message: message.into(),
        });
    }

    pub fn busy(&self) -> bool {
        self.state != State::Idle
    }

    /// Stops what runs; its ending is reported as cancelled.
    pub fn cancel(&self) {
        self.cancel.store(true, Ordering::SeqCst);
    }

    /// Starts an operation whose events come back numbered, so a replaced one is ignored.
    fn start(&mut self, run: impl FnOnce(Sender<Event>, Arc<AtomicBool>) + Send + 'static) {
        self.cancel();
        self.operation += 1;
        self.cancel = Arc::default();
        let (operation, cancel, events) =
            (self.operation, self.cancel.clone(), self.events.clone());
        let (tx, rx) = mpsc::channel();
        std::thread::spawn(move || run(tx, cancel));
        std::thread::spawn(move || {
            for event in rx {
                if events
                    .send(Input::Engine(operation, Box::new(event)))
                    .is_err()
                {
                    break;
                }
            }
        });
    }

    pub fn request(&mut self, request: Request) {
        match request {
            Request::Inspect { protocol, url } => self.inspect(protocol, &url),
            Request::Download { video, quality } => self.download(video, quality),
            Request::Cancel {} => {
                if self.busy() {
                    self.cancel();
                } else {
                    self.reply(Reply::Cancelled);
                }
            }
            // A missing file or player changes nothing in the popup.
            Request::Show {} => {
                if let Some(path) = &self.saved {
                    let _ = crate::platform::reveal(path);
                }
            }
            Request::Play {} => {
                if let Some(path) = &self.saved {
                    let _ = crate::platform::open_file(path);
                }
            }
        }
    }

    fn inspect(&mut self, protocol: u32, url: &str) {
        if matches!(self.state, State::Downloading(_)) {
            return self.fail("A download is still running. Wait for it or cancel it first.");
        }
        self.state = State::Idle;
        self.cancel();
        self.operation += 1;
        self.videos.clear();
        self.offers.clear();
        self.saved = None;
        if protocol != PROTOCOL {
            return self.fail(
                "The browser extension and stream-dlp are different versions. Update stream-dlp, then set the extension up again from its Settings page.",
            );
        }
        if !(self.engine.ready)() {
            return self.fail(
                "stream-dlp's download tools are missing. Open stream-dlp, go to Settings and install them.",
            );
        }
        let link = match engine::parse_link(url) {
            Ok(link) => link,
            Err(error) => return self.fail(explain(&error)),
        };
        let inspect = self.engine.inspect;
        self.start(move |tx, cancel| inspect(link, None, tx, cancel));
        self.state = State::Inspecting;
    }

    fn download(&mut self, video: usize, quality: usize) {
        if self.busy() {
            return self.fail("stream-dlp is still busy. Wait a moment and try again.");
        }
        let chosen = self.videos.get(video).and_then(|found| {
            let format = *self.offers.get(video)?.get(quality)?;
            Some((found.identity(), found.formats.get(format)?.clone()))
        });
        let Some((media, format)) = chosen else {
            return self.fail("That video is no longer listed. Close this window and try again.");
        };
        let folder = self
            .folder
            .clone()
            .filter(|folder| std::fs::create_dir_all(folder).is_ok());
        let Some(folder) = folder else {
            return self.fail(
                "Your Downloads folder could not be found. Download this video in the stream-dlp app instead.",
            );
        };
        let download = self.engine.download;
        self.start(move |tx, cancel| download(media, format, folder, None, tx, cancel));
        self.state = State::Downloading(video);
        self.reply(Reply::Progress {
            fraction: 0.,
            detail: String::new(),
        });
    }

    fn found(&mut self, mut videos: Vec<Video>) {
        videos.truncate(MAX_VIDEOS);
        videos.retain(|video| !video.formats.is_empty());
        if videos.is_empty() {
            return self.fail("No downloadable video was found on this page.");
        }
        self.offers = videos.iter().map(offer).collect();
        let list = videos
            .iter()
            .zip(&self.offers)
            .map(|(video, offered)| Found {
                title: shorten(&video.title),
                creator: shorten(video.creator_label()),
                duration: video.duration_label(),
                site: video.source.label().to_owned(),
                qualities: offered
                    .iter()
                    .enumerate()
                    .map(|(position, &format)| quality_label(&video.formats[format], position == 0))
                    .collect(),
            })
            .collect();
        self.videos = videos;
        self.reply(Reply::Found { videos: list });
    }

    pub fn engine_event(&mut self, operation: u64, event: Event) {
        if operation != self.operation || !self.busy() {
            return;
        }
        match event {
            Event::Line(line) => {
                if line == "[Merger]" {
                    self.reply(Reply::Finishing);
                } else if let Some((fraction, detail)) = engine::progress(&line) {
                    self.reply(Reply::Progress { fraction, detail });
                }
                return;
            }
            Event::Loaded(video) => self.found(vec![video]),
            Event::Entries(videos) => self.found(videos),
            Event::Complete(done) => {
                if let State::Downloading(video) = self.state
                    && let Some(video) = self.videos.get(video)
                {
                    (self.engine.record)(&done, &video.title);
                }
                let name = done.path.file_name().unwrap_or_default();
                let folder = done.path.parent().unwrap_or(&done.path);
                self.reply(Reply::Saved {
                    name: name.to_string_lossy().into_owned(),
                    folder: folder.display().to_string(),
                });
                self.saved = Some(done.path);
            }
            Event::Failed(error) => self.fail(explain(&error)),
            Event::Cancelled => self.reply(Reply::Cancelled),
        }
        self.state = State::Idle;
    }

    /// Called when nothing arrived for a while.
    pub fn heartbeat(&mut self) {
        if self.busy() && self.last_reply.elapsed() >= HEARTBEAT {
            self.reply(Reply::Working);
        }
    }
}

/// Runs the download conversation until the browser closes the port, and returns the exit code.
pub fn serve<R, W>(first: Request, mut input: R, output: W) -> i32
where
    R: Read + Send + 'static,
    W: Write,
{
    let (tx, rx) = mpsc::channel();
    let _ = tx.send(Input::Request(first));
    let reader = tx.clone();
    std::thread::spawn(move || {
        loop {
            let next = match framing::read_message::<Request>(&mut input) {
                Ok(request) => Input::Request(request),
                Err(FrameError::Closed) => Input::Closed,
                Err(_) => Input::Invalid,
            };
            let end = !matches!(next, Input::Request(_));
            if reader.send(next).is_err() || end {
                break;
            }
        }
    });
    let mut session = Session::new(output, Engine::real(), tx, dirs::download_dir());
    let code = run(&mut session, &rx);
    // The helpers stop with their whole process tree; give them the time to.
    session.cancel();
    let deadline = Instant::now() + STOP_WAIT;
    while session.busy() {
        match rx.recv_timeout(deadline.saturating_duration_since(Instant::now())) {
            Ok(Input::Engine(operation, event)) => session.engine_event(operation, *event),
            Ok(_) => {}
            Err(_) => break,
        }
    }
    code
}

fn run<W: Write>(session: &mut Session<W>, rx: &Receiver<Input>) -> i32 {
    loop {
        match rx.recv_timeout(HEARTBEAT) {
            Ok(Input::Request(request)) => session.request(request),
            Ok(Input::Engine(operation, event)) => session.engine_event(operation, *event),
            Ok(Input::Closed) | Err(RecvTimeoutError::Disconnected) => return 0,
            Ok(Input::Invalid) => return EXIT_PROTOCOL_ERROR,
            Err(RecvTimeoutError::Timeout) => session.heartbeat(),
        }
        if session.broken {
            return 0;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::Source;
    use std::sync::Mutex;

    const PAGE: &str = "https://www.youtube.com/watch?v=abcdefghijk";

    #[derive(Clone, Default)]
    struct Output(Arc<Mutex<Vec<u8>>>);

    impl Write for Output {
        fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
            self.0.lock().unwrap().extend_from_slice(bytes);
            Ok(bytes.len())
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }

    impl Output {
        /// Every reply written so far, and forgets them.
        fn take(&self) -> Vec<serde_json::Value> {
            let bytes = std::mem::take(&mut *self.0.lock().unwrap());
            let mut reader = &bytes[..];
            std::iter::from_fn(|| framing::read_message(&mut reader).ok()).collect()
        }
    }

    fn video(index: usize) -> Video {
        let mut video = engine::parse_video(
            &serde_json::json!({"id": format!("id{index}"), "duration": 75, "formats": [
                {"format_id": "hd", "vcodec": "avc1", "acodec": "mp4a", "height": 1080, "width": 1920, "filesize": 41943040},
                {"format_id": "hd2", "vcodec": "vp9", "acodec": "opus", "height": 1080, "width": 1920},
                {"format_id": "sd", "vcodec": "avc1", "acodec": "mp4a", "height": 360, "width": 640}
            ]})
            .to_string(),
        )
        .unwrap();
        video.source_url = PAGE.into();
        video.entry_index = Some(index);
        video.title = format!("Synthetic video {index}");
        video
    }

    fn inspect_one(_: Link, _: Option<SessionCookies>, tx: Sender<Event>, _: Arc<AtomicBool>) {
        let _ = tx.send(Event::Loaded(video(1)));
    }

    fn inspect_two(_: Link, _: Option<SessionCookies>, tx: Sender<Event>, _: Arc<AtomicBool>) {
        let _ = tx.send(Event::Entries(vec![video(1), video(2)]));
    }

    fn inspect_sign_in(_: Link, _: Option<SessionCookies>, tx: Sender<Event>, _: Arc<AtomicBool>) {
        let _ = tx.send(Event::Failed(EngineError::SignInNeeded(Source::YouTube)));
    }

    /// Reports the format and session it was given, then saves into the folder.
    fn download(
        media: MediaIdentity,
        format: Format,
        folder: PathBuf,
        session: Option<SessionCookies>,
        tx: Sender<Event>,
        _: Arc<AtomicBool>,
    ) {
        assert!(session.is_none());
        let _ = tx.send(Event::Line("__PROGRESS__ 42.0%|1.00MiB/s|00:05".into()));
        let _ = tx.send(Event::Line("[Merger]".into()));
        let name = format!("video {}.mp4", format.format_id);
        let _ = tx.send(Event::Complete(CompletedDownload {
            path: folder.join(name),
            media,
        }));
    }

    /// Runs until cancelled.
    fn download_until_cancelled(
        _: MediaIdentity,
        _: Format,
        _: PathBuf,
        _: Option<SessionCookies>,
        tx: Sender<Event>,
        cancel: Arc<AtomicBool>,
    ) {
        while !cancel.load(Ordering::SeqCst) {
            std::thread::sleep(Duration::from_millis(5));
        }
        let _ = tx.send(Event::Cancelled);
    }

    fn engine() -> Engine {
        Engine {
            ready: || true,
            inspect: inspect_one,
            download,
            record: |_, _| {},
        }
    }

    struct Host {
        session: Session<Output>,
        rx: Receiver<Input>,
        output: Output,
        folder: tempfile::TempDir,
    }

    impl Host {
        fn new(engine: Engine) -> Self {
            let (tx, rx) = mpsc::channel();
            let output = Output::default();
            let folder = tempfile::tempdir().unwrap();
            let session = Session::new(output.clone(), engine, tx, Some(folder.path().into()));
            Self {
                session,
                rx,
                output,
                folder,
            }
        }

        /// Sends a request and waits for what it started to end.
        fn ask(&mut self, json: &str) -> Vec<serde_json::Value> {
            self.session.request(serde_json::from_str(json).unwrap());
            while self.session.busy() {
                match self.rx.recv_timeout(Duration::from_secs(10)).unwrap() {
                    Input::Engine(operation, event) => self.session.engine_event(operation, *event),
                    _ => unreachable!(),
                }
            }
            self.output.take()
        }

        fn inspect(&mut self) -> Vec<serde_json::Value> {
            self.ask(&format!(
                r#"{{"type":"inspect","protocol":{PROTOCOL},"url":"{PAGE}"}}"#
            ))
        }
    }

    #[test]
    fn a_page_is_found_with_one_quality_per_resolution_best_first() {
        let mut host = Host::new(engine());
        assert_eq!(
            host.inspect(),
            [serde_json::json!({"type": "found", "videos": [{
                "title": "Synthetic video 1",
                "creator": "Unknown creator",
                "duration": "1:15",
                "site": "YouTube",
                "qualities": ["Best quality · 1080p · 40 MB", "360p"],
            }]})]
        );
    }

    #[test]
    fn a_download_reports_progress_and_the_saved_file_without_a_session() {
        let mut host = Host::new(engine());
        host.inspect();
        let replies = host.ask(r#"{"type":"download","video":0,"quality":1}"#);
        assert_eq!(
            replies,
            [
                serde_json::json!({"type": "progress", "fraction": 0.0, "detail": ""}),
                serde_json::json!({"type": "progress", "fraction": 0.42, "detail": "1.00MiB/s · 00:05 remaining"}),
                serde_json::json!({"type": "finishing"}),
                // The second quality offered is the third format: the 360p one.
                serde_json::json!({"type": "saved", "name": "video sd.mp4", "folder": host.folder.path().display().to_string()}),
            ]
        );
        assert_eq!(
            host.session.saved,
            Some(host.folder.path().join("video sd.mp4"))
        );
    }

    #[test]
    fn a_page_with_several_videos_lists_each_and_downloads_the_chosen_one() {
        let mut host = Host::new(Engine {
            inspect: inspect_two,
            ..engine()
        });
        let found = host.inspect();
        assert_eq!(found[0]["videos"].as_array().unwrap().len(), 2);
        assert_eq!(found[0]["videos"][1]["title"], "Synthetic video 2");
        let replies = host.ask(r#"{"type":"download","video":1,"quality":0}"#);
        assert_eq!(replies.last().unwrap()["name"], "video hd.mp4");
        // A video or quality that was never listed starts nothing.
        for request in [
            r#"{"type":"download","video":2,"quality":0}"#,
            r#"{"type":"download","video":0,"quality":2}"#,
        ] {
            let replies = host.ask(request);
            assert_eq!(replies.len(), 1, "{request}");
            assert_eq!(replies[0]["type"], "failed");
        }
    }

    #[test]
    fn links_versions_and_missing_tools_are_refused_before_anything_runs() {
        fn never(_: Link, _: Option<SessionCookies>, _: Sender<Event>, _: Arc<AtomicBool>) {
            panic!("inspection started");
        }
        let mut host = Host::new(Engine {
            inspect: never,
            ..engine()
        });
        for request in [
            r#"{"type":"inspect","protocol":1,"url":"chrome://extensions"}"#,
            r#"{"type":"inspect","protocol":1,"url":"https://user:secret@www.youtube.com/watch?v=abcdefghijk"}"#,
            r#"{"type":"inspect","protocol":1,"url":"https://www.youtube.com.example.org/watch?v=abcdefghijk"}"#,
            r#"{"type":"inspect","protocol":2,"url":"https://www.youtube.com/watch?v=abcdefghijk"}"#,
        ] {
            let replies = host.ask(request);
            assert_eq!(replies.len(), 1, "{request}");
            assert_eq!(replies[0]["type"], "failed", "{request}");
            // A message never repeats the link.
            assert!(!replies[0]["message"].as_str().unwrap().contains("secret"));
        }
        let mut host = Host::new(Engine {
            ready: || false,
            inspect: never,
            ..engine()
        });
        let replies = host.inspect();
        assert!(
            replies[0]["message"]
                .as_str()
                .unwrap()
                .contains("download tools")
        );
        // Nothing was found, so nothing can be downloaded, shown or played.
        assert_eq!(
            host.ask(r#"{"type":"download","video":0,"quality":0}"#)[0]["type"],
            "failed"
        );
        assert!(host.ask(r#"{"type":"show"}"#).is_empty());
        assert!(host.ask(r#"{"type":"play"}"#).is_empty());
    }

    #[test]
    fn a_sign_in_error_points_at_the_app() {
        let mut host = Host::new(Engine {
            inspect: inspect_sign_in,
            ..engine()
        });
        let replies = host.inspect();
        assert_eq!(
            replies,
            [serde_json::json!({
                "type": "failed",
                "message": "YouTube asks you to sign in for this video. Open the stream-dlp app and download it there.",
            })]
        );
    }

    #[test]
    fn cancel_stops_a_download_and_a_closed_port_stops_the_host() {
        let mut host = Host::new(Engine {
            download: download_until_cancelled,
            ..engine()
        });
        host.inspect();
        host.session
            .request(serde_json::from_str(r#"{"type":"download","video":0,"quality":0}"#).unwrap());
        assert!(host.session.busy());
        // Another page cannot replace a running download.
        host.session.request(Request::Inspect {
            protocol: PROTOCOL,
            url: PAGE.into(),
        });
        assert!(host.session.busy());
        let replies = host.ask(r#"{"type":"cancel"}"#);
        assert_eq!(replies.last().unwrap()["type"], "cancelled");
        assert_eq!(host.ask(r#"{"type":"cancel"}"#)[0]["type"], "cancelled");

        // Through `serve`: the first request runs, and the port closing ends it with code 0.
        let first = Request::Inspect {
            protocol: PROTOCOL,
            url: "not a link at all".into(),
        };
        let output = Output::default();
        assert_eq!(serve(first, std::io::empty(), output.clone()), 0);
        assert_eq!(output.take()[0]["type"], "failed");
        // Anything that is not a request ends the host with an error.
        let junk = framing::frame(br#"{"type":"eval","code":"x"}"#);
        let first = Request::Cancel {};
        assert_eq!(
            serve(first, std::io::Cursor::new(junk), Output::default()),
            EXIT_PROTOCOL_ERROR
        );
    }

    #[test]
    fn requests_have_exactly_the_documented_shapes() {
        assert_eq!(
            serde_json::from_str::<Request>(r#"{"type":"inspect","protocol":1,"url":"x"}"#)
                .unwrap(),
            Request::Inspect {
                protocol: 1,
                url: "x".into()
            }
        );
        for text in [
            r#"{"type":"inspect","protocol":1,"url":"x","folder":"C:\\"}"#,
            r#"{"type":"download","video":0,"quality":0,"path":"C:\\x"}"#,
            r#"{"type":"show","path":"C:\\x"}"#,
            r#"{"type":"download","video":-1,"quality":0}"#,
            r#"{"type":"hello","protocol":1}"#,
            r#"{"type":"run","command":"x"}"#,
        ] {
            assert!(serde_json::from_str::<Request>(text).is_err(), "{text}");
        }
    }
}
