use crate::icons::Bitmap;
use std::sync::mpsc::{channel, Receiver, RecvTimeoutError, Sender};
use std::time::Duration;
use windows::Foundation::TypedEventHandler;
use windows::Media::Control::{
    CurrentSessionChangedEventArgs, GlobalSystemMediaTransportControlsSession,
    GlobalSystemMediaTransportControlsSessionManager, GlobalSystemMediaTransportControlsSessionPlaybackStatus,
    MediaPropertiesChangedEventArgs, PlaybackInfoChangedEventArgs, SessionsChangedEventArgs,
    TimelinePropertiesChangedEventArgs,
};
use windows::Storage::Streams::{DataReader, IRandomAccessStreamReference};
use windows::Win32::System::Com::{CoInitializeEx, CoUninitialize, COINIT_MULTITHREADED};

pub enum ArtUpdate {
    Unchanged,
    None,
    New(Bitmap),
}

pub struct Snapshot {
    pub has_media: bool,
    pub title: String,
    pub artist: String,
    pub album: String,
    pub playing: bool,
    pub position_ms: i64,
    pub duration_ms: i64,
    pub can_seek: bool,
    pub can_prev: bool,
    pub can_next: bool,
    pub art: ArtUpdate,
    pub app: String,
}

pub enum Command {
    Refresh,
    PlayPause,
    Next,
    Prev,
    SeekMs(i64),
}

pub struct Media {
    pub commands: Sender<Command>,
    pub snapshots: Receiver<Snapshot>,
}

fn read_art(r: Option<IRandomAccessStreamReference>) -> Option<Vec<u8>> {
    let stream = r?.OpenReadAsync().ok()?.join().ok()?;
    let reader = DataReader::CreateDataReader(&stream).ok()?;
    let mut all = Vec::new();
    loop {
        let n = reader.LoadAsync(65536).ok()?.join().ok()?;
        if n == 0 {
            break;
        }
        let mut chunk = vec![0u8; n as usize];
        reader.ReadBytes(&mut chunk).ok()?;
        all.extend_from_slice(&chunk);
        if all.len() > 8 * 1024 * 1024 {
            return None;
        }
    }
    (!all.is_empty()).then_some(all)
}

static PROPS_DIRTY: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

struct ArtState {
    key: String,
    hash: u64,
    since: std::time::Instant,
}

fn fnv(bytes: &[u8]) -> u64 {
    let mut h: u64 = 0xcbf29ce484222325;
    for b in bytes {
        h ^= *b as u64;
        h = h.wrapping_mul(0x100000001b3);
    }
    h
}

struct Subscriptions {
    session: Option<GlobalSystemMediaTransportControlsSession>,
    tokens: (i64, i64, i64),
}

impl Subscriptions {
    fn drop_session(&mut self) {
        if let Some(s) = self.session.take() {
            let _ = s.RemoveMediaPropertiesChanged(self.tokens.0);
            let _ = s.RemovePlaybackInfoChanged(self.tokens.1);
            let _ = s.RemoveTimelinePropertiesChanged(self.tokens.2);
        }
    }

    fn follow(&mut self, session: Option<GlobalSystemMediaTransportControlsSession>, tx: &Sender<Command>) {
        let same = match (&self.session, &session) {
            (Some(a), Some(b)) => a.SourceAppUserModelId().ok() == b.SourceAppUserModelId().ok(),
            (None, None) => true,
            _ => false,
        };
        if same {
            return;
        }
        self.drop_session();
        let Some(s) = session else { return };
        let t1 = tx.clone();
        let a = s.MediaPropertiesChanged(&TypedEventHandler::<_, MediaPropertiesChangedEventArgs>::new(move |_, _| {
            PROPS_DIRTY.store(true, std::sync::atomic::Ordering::Relaxed);
            let _ = t1.send(Command::Refresh);
            Ok(())
        }));
        let t2 = tx.clone();
        let b = s.PlaybackInfoChanged(&TypedEventHandler::<_, PlaybackInfoChangedEventArgs>::new(move |_, _| {
            let _ = t2.send(Command::Refresh);
            Ok(())
        }));
        let t3 = tx.clone();
        let c = s.TimelinePropertiesChanged(&TypedEventHandler::<_, TimelinePropertiesChangedEventArgs>::new(move |_, _| {
            let _ = t3.send(Command::Refresh);
            Ok(())
        }));
        self.tokens = (a.unwrap_or(0), b.unwrap_or(0), c.unwrap_or(0));
        self.session = Some(s);
    }
}

#[allow(unused_assignments)]
pub fn spawn(notify: impl Fn() + Send + 'static) -> Media {
    let (cmd_tx, cmd_rx) = channel::<Command>();
    let (snap_tx, snap_rx) = channel::<Snapshot>();
    let tx_for_events = cmd_tx.clone();
    std::thread::spawn(move || {
        unsafe {
            let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        }
        let Some(manager) = GlobalSystemMediaTransportControlsSessionManager::RequestAsync().ok().and_then(|o| o.join().ok())
        else {
            crate::log::line("media", "manajer sesi tidak tersedia");
            return;
        };
        let t = tx_for_events.clone();
        let _ = manager.CurrentSessionChanged(&TypedEventHandler::<_, CurrentSessionChangedEventArgs>::new(move |_, _| {
            let _ = t.send(Command::Refresh);
            Ok(())
        }));
        let t = tx_for_events.clone();
        let _ = manager.SessionsChanged(&TypedEventHandler::<_, SessionsChangedEventArgs>::new(move |_, _| {
            let _ = t.send(Command::Refresh);
            Ok(())
        }));

        let mut subs = Subscriptions { session: None, tokens: (0, 0, 0) };
        let mut art_state = ArtState { key: String::new(), hash: 0, since: std::time::Instant::now() };
        let mut pending = true;
        let mut quiet = false;
        let mut last = String::new();

        loop {
            if pending {
                pending = false;
                let current = choose(&manager);
                let id = current.as_ref().and_then(|s| s.SourceAppUserModelId().ok()).map(|h| h.to_string()).unwrap_or_default();
                let sig = format!("{id}|{}", current.as_ref().is_some_and(is_playing));
                let changed = sig != last;
                last = sig;
                if !quiet || changed {
                    subs.follow(current.clone(), &tx_for_events);
                    let recheck = PROPS_DIRTY.swap(false, std::sync::atomic::Ordering::Relaxed);
                    let snap = build(current.as_ref(), &mut art_state, recheck);
                    if snap_tx.send(snap).is_err() {
                        return;
                    }
                    notify();
                }
                quiet = false;
            }
            match cmd_rx.recv_timeout(Duration::from_secs(3)) {
                Err(RecvTimeoutError::Timeout) => {
                    pending = true;
                    quiet = true;
                }
                Ok(Command::Refresh) => {
                    let mut pending_cmd = None;
                    loop {
                        match cmd_rx.recv_timeout(Duration::from_millis(80)) {
                            Ok(Command::Refresh) => continue,
                            Ok(other) => {
                                pending_cmd = Some(other);
                                break;
                            }
                            Err(RecvTimeoutError::Timeout) => break,
                            Err(RecvTimeoutError::Disconnected) => return,
                        }
                    }
                    if let Some(other) = pending_cmd {
                        let is_seek = matches!(other, Command::SeekMs(_));
                        act(&manager, subs.session.as_ref(), other);
                        std::thread::sleep(Duration::from_millis(if is_seek { 220 } else { 180 }));
                    }
                    pending = true;
                }
                Ok(other) => {
                    let is_seek = matches!(other, Command::SeekMs(_));
                    act(&manager, subs.session.as_ref(), other);
                    std::thread::sleep(Duration::from_millis(if is_seek { 220 } else { 180 }));
                    pending = true;
                }
                Err(RecvTimeoutError::Disconnected) => return,
            }
        }
    });
    Media { commands: cmd_tx, snapshots: snap_rx }
}

fn is_playing(s: &GlobalSystemMediaTransportControlsSession) -> bool {
    s.GetPlaybackInfo()
        .ok()
        .and_then(|p| p.PlaybackStatus().ok())
        .is_some_and(|st| st == GlobalSystemMediaTransportControlsSessionPlaybackStatus::Playing)
}

fn has_title(s: &GlobalSystemMediaTransportControlsSession) -> bool {
    s.TryGetMediaPropertiesAsync().ok().and_then(|o| o.join().ok()).and_then(|p| p.Title().ok()).is_some_and(|t| !t.is_empty())
}

fn choose(manager: &GlobalSystemMediaTransportControlsSessionManager) -> Option<GlobalSystemMediaTransportControlsSession> {
    let current = manager.GetCurrentSession().ok();
    if current.as_ref().is_some_and(is_playing) {
        return current;
    }
    let all: Vec<_> = manager.GetSessions().ok().map(|v| v.into_iter().collect()).unwrap_or_default();
    if let Some(s) = all.iter().find(|s| is_playing(s) && has_title(s)) {
        return Some(s.clone());
    }
    if current.as_ref().is_some_and(has_title) {
        return current;
    }
    all.into_iter().find(has_title).or(current)
}

fn try_transport(s: &GlobalSystemMediaTransportControlsSession, cmd: &Command) -> (bool, bool, &'static str, u16) {
    let ctrls = s.GetPlaybackInfo().ok().and_then(|p| p.Controls().ok());
    match cmd {
        Command::PlayPause => {
            let en = ctrls.as_ref().and_then(|c| c.IsPlayPauseToggleEnabled().ok()).unwrap_or(true);
            let ok = s.TryTogglePlayPauseAsync().and_then(|o| o.join()).unwrap_or(false);
            (ok, en, "playpause", 0xB3)
        }
        Command::Next => {
            let en = ctrls.as_ref().and_then(|c| c.IsNextEnabled().ok()).unwrap_or(true);
            let ok = s.TrySkipNextAsync().and_then(|o| o.join()).unwrap_or(false);
            (ok, en, "next", 0xB0)
        }
        Command::Prev => {
            let en = ctrls.as_ref().and_then(|c| c.IsPreviousEnabled().ok()).unwrap_or(true);
            let ok = s.TrySkipPreviousAsync().and_then(|o| o.join()).unwrap_or(false);
            (ok, en, "prev", 0xB1)
        }
        Command::SeekMs(_) | Command::Refresh => (true, true, "", 0),
    }
}

fn act(manager: &GlobalSystemMediaTransportControlsSessionManager, session: Option<&GlobalSystemMediaTransportControlsSession>, cmd: Command) {
    match cmd {
        Command::PlayPause | Command::Next | Command::Prev => {
            let mut res = session.map(|s| try_transport(s, &cmd));
            if !res.is_some_and(|r| r.0) {
                let fresh = choose(manager);
                if let Some(ref f) = fresh {
                    res = Some(try_transport(f, &cmd));
                }
                if !res.is_some_and(|r| r.0) {
                    let (label, vk, enabled) = match (&cmd, res) {
                        (_, Some((_, en, lbl, vk))) => (lbl, vk, en),
                        (Command::Next, None) => ("next", 0xB0, false),
                        (Command::Prev, None) => ("prev", 0xB1, false),
                        _ => ("playpause", 0xB3, false),
                    };
                    let app = fresh
                        .as_ref()
                        .or(session)
                        .and_then(|s| s.SourceAppUserModelId().ok())
                        .map(|h| h.to_string())
                        .unwrap_or_default();
                    crate::log::line("media", &format!("{label}: smtc gagal (enabled={enabled} app={app}), fallback vk=0x{vk:02X}"));
                    crate::keys::media_key(vk);
                }
            }
        }
        Command::SeekMs(ms) => {
            let target_s = session.cloned().or_else(|| choose(manager));
            let Some(s) = target_s else { return };
            let base = s.GetTimelineProperties().ok().and_then(|t| t.StartTime().ok()).map(|v| v.Duration).unwrap_or(0);
            let target = base.saturating_add(ms.max(0).saturating_mul(10_000));
            let ok = s.TryChangePlaybackPositionAsync(target).and_then(|o| o.join()).unwrap_or(false);
            if !ok {
                crate::log::line("media", &format!("seek gagal ke {ms}ms"));
            }
        }
        Command::Refresh => {}
    }
}

fn now_filetime_100ns() -> i64 {
    const EPOCH_DIFF_100NS: i64 = 116_444_736_000_000_000;
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| (d.as_nanos() / 100) as i64 + EPOCH_DIFF_100NS)
        .unwrap_or(0)
}

fn compute_timeline_ms(start_100ns: i64, end_100ns: i64, pos_100ns: i64, updated_100ns: i64, now_100ns: i64, playing: bool) -> (i64, i64) {
    let dur_ms = ((end_100ns - start_100ns) / 10_000).max(0);
    let mut pos_ms = ((pos_100ns - start_100ns) / 10_000).max(0);
    if playing && updated_100ns > 0 {
        let elapsed_ms = (now_100ns - updated_100ns) / 10_000;
        if elapsed_ms > 0 && (dur_ms == 0 || elapsed_ms <= dur_ms + 60_000) {
            pos_ms = pos_ms.saturating_add(elapsed_ms);
        }
    }
    if dur_ms > 0 {
        pos_ms = pos_ms.min(dur_ms);
    }
    (pos_ms, dur_ms)
}

fn build(session: Option<&GlobalSystemMediaTransportControlsSession>, art_state: &mut ArtState, recheck: bool) -> Snapshot {
    let empty = |st: &mut ArtState| {
        st.key.clear();
        st.hash = 0;
        Snapshot {
            has_media: false,
            title: String::new(),
            artist: String::new(),
            album: String::new(),
            playing: false,
            position_ms: 0,
            duration_ms: 0,
            can_seek: false,
            can_prev: false,
            can_next: false,
            art: ArtUpdate::None,
            app: String::new(),
        }
    };
    let Some(s) = session else { return empty(art_state) };
    let Some(props) = s.TryGetMediaPropertiesAsync().ok().and_then(|o| o.join().ok()) else { return empty(art_state) };
    let title = props.Title().map(|t| t.to_string()).unwrap_or_default();
    if title.is_empty() {
        return empty(art_state);
    }
    let artist = props.Artist().map(|t| t.to_string()).unwrap_or_default();
    let album = props.AlbumTitle().map(|t| t.to_string()).unwrap_or_default();

    let key = format!("{title}\u{1}{artist}");
    let new_track = art_state.key != key;
    if new_track {
        art_state.key = key;
        art_state.hash = 0;
        art_state.since = std::time::Instant::now();
    }
    let art = if new_track || recheck || art_state.since.elapsed() < Duration::from_secs(8) {
        match read_art(props.Thumbnail().ok()) {
            Some(bytes) => {
                let h = fnv(&bytes);
                if h == art_state.hash && !new_track {
                    ArtUpdate::Unchanged
                } else {
                    art_state.hash = h;
                    match crate::wic::decode_square(&bytes, 128) {
                        Some(bmp) => ArtUpdate::New(bmp),
                        None if new_track => ArtUpdate::None,
                        None => ArtUpdate::Unchanged,
                    }
                }
            }
            None if new_track => ArtUpdate::None,
            None => ArtUpdate::Unchanged,
        }
    } else {
        ArtUpdate::Unchanged
    };

    let playback = s.GetPlaybackInfo().ok();
    let playing = playback
        .as_ref()
        .and_then(|p| p.PlaybackStatus().ok())
        .is_some_and(|st| st == GlobalSystemMediaTransportControlsSessionPlaybackStatus::Playing);
    let ctrls = playback.as_ref().and_then(|p| p.Controls().ok());
    let ctrl_seek = ctrls.as_ref().and_then(|c| c.IsPlaybackPositionEnabled().ok()).unwrap_or(false);
    let can_prev = ctrls.as_ref().and_then(|c| c.IsPreviousEnabled().ok()).unwrap_or(true);
    let can_next = ctrls.as_ref().and_then(|c| c.IsNextEnabled().ok()).unwrap_or(true);
    let (position_ms, duration_ms, range_seek) = match s.GetTimelineProperties() {
        Ok(t) => {
            let dt = |r: windows::core::Result<windows::Foundation::TimeSpan>| r.map(|v| v.Duration).unwrap_or(0);
            let start = dt(t.StartTime());
            let end = dt(t.EndTime());
            let pos = dt(t.Position());
            let updated = t.LastUpdatedTime().map(|d| d.UniversalTime).unwrap_or(0);
            let range = t.MaxSeekTime().ok().zip(t.MinSeekTime().ok()).is_some_and(|(mx, mn)| mx.Duration > mn.Duration);
            let (pms, dms) = compute_timeline_ms(start, end, pos, updated, now_filetime_100ns(), playing);
            (pms, dms, range)
        }
        Err(_) => (0, 0, false),
    };
    let can_seek = ctrl_seek || range_seek;
    let app = s.SourceAppUserModelId().map(|h| h.to_string()).unwrap_or_default();
    Snapshot { has_media: true, title, artist, album, playing, position_ms, duration_ms, can_seek, can_prev, can_next, art, app }
}

pub fn pause_app(exe_stem: String, done: impl FnOnce(Vec<String>) + Send + 'static) {
    let needle = exe_stem.to_ascii_lowercase();
    std::thread::spawn(move || {
        let com = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED).is_ok() };
        let mut paused = Vec::new();
        if let Some(m) = GlobalSystemMediaTransportControlsSessionManager::RequestAsync().ok().and_then(|o| o.join().ok()) {
            if let Ok(list) = m.GetSessions() {
                for s in list {
                    let id = s.SourceAppUserModelId().map(|h| h.to_string()).unwrap_or_default();
                    if !id.to_ascii_lowercase().contains(&needle) {
                        continue;
                    }
                    let playing = s.GetPlaybackInfo().and_then(|i| i.PlaybackStatus()).map(|p| p == GlobalSystemMediaTransportControlsSessionPlaybackStatus::Playing).unwrap_or(false);
                    if playing && s.TryPauseAsync().and_then(|o| o.join()).unwrap_or(false) {
                        paused.push(id);
                    }
                }
            }
        }
        if com {
            unsafe { CoUninitialize(); }
        }
        done(paused);
    });
}

pub fn resume_ids(ids: Vec<String>) {
    if ids.is_empty() {
        return;
    }
    std::thread::spawn(move || {
        let com = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED).is_ok() };
        if let Some(m) = GlobalSystemMediaTransportControlsSessionManager::RequestAsync().ok().and_then(|o| o.join().ok()) {
            if let Ok(list) = m.GetSessions() {
                for s in list {
                    let id = s.SourceAppUserModelId().map(|h| h.to_string()).unwrap_or_default();
                    if ids.contains(&id) {
                        let _ = s.TryPlayAsync().and_then(|o| o.join());
                    }
                }
            }
        }
        if com {
            unsafe { CoUninitialize(); }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn timeline_extrapolates_only_while_playing_and_offsets_start() {
        let s = 10_000i64 * 10_000;
        let e = 130_000i64 * 10_000;
        let p = 40_000i64 * 10_000;
        let upd = 1_000_000i64 * 10_000;
        let now = 1_005_000i64 * 10_000;
        assert_eq!(compute_timeline_ms(s, e, p, upd, now, true), (35_000, 120_000));
        assert_eq!(compute_timeline_ms(s, e, p, upd, now, false), (30_000, 120_000));
        assert_eq!(compute_timeline_ms(s, e, p, 0, now, true), (30_000, 120_000));
        assert_eq!(compute_timeline_ms(s, e, p, upd, upd + 200_000 * 10_000, true), (30_000, 120_000));
        assert_eq!(compute_timeline_ms(s, e, e - 10_000 * 10_000, upd, now + 15_000 * 10_000, true), (120_000, 120_000));
    }
}
