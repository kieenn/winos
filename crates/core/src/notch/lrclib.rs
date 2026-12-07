use super::json::{self, Json};

pub const API: &str = "https://lrclib.net/api";

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Track {
    pub title: String,
    pub artist: String,
    pub album: String,
    pub duration_s: Option<u32>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Found {
    pub synced: Option<String>,
    pub plain: Option<String>,
    pub instrumental: bool,
}

impl Found {
    pub fn text(&self) -> String {
        if self.instrumental {
            return String::new();
        }
        self.synced.clone().filter(|s| !s.trim().is_empty()).or_else(|| self.plain.clone()).unwrap_or_default()
    }
}

pub fn encode(s: &str) -> String {
    let mut out = String::with_capacity(s.len() * 3);
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~') {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

const NOISE: [&str; 21] = [
    "official", "official mv", "music video", "lyric video", "video", "audio", "lyric", "lyrics", "visualizer", "visualiser", "mv", "m/v", "full hd", "hd", "4k", "remaster", "remastered",
    "explicit", "clean", "color coded", "vietsub",
];

fn fold_fancy_char(c: char) -> char {
    let u = c as u32;
    if (0x1D400..=0x1D6A3).contains(&u) {
        let off = (u - 0x1D400) % 52;
        return char::from_u32(if off < 26 { b'A' as u32 + off } else { b'a' as u32 + (off - 26) }).unwrap_or(c);
    }
    if (0x1D7CE..=0x1D7FF).contains(&u) {
        return char::from_u32(b'0' as u32 + (u - 0x1D7CE) % 10).unwrap_or(c);
    }
    if (0xFF01..=0xFF5E).contains(&u) {
        return char::from_u32(u - 0xFEE0).unwrap_or(c);
    }
    match u {
        0x3000 => ' ',
        0x2102 => 'C',
        0x210B | 0x210C | 0x210D => 'H',
        0x210E => 'h',
        0x2110 | 0x2111 => 'I',
        0x2112 => 'L',
        0x2115 => 'N',
        0x2119 => 'P',
        0x211A => 'Q',
        0x211B | 0x211C | 0x211D => 'R',
        0x2124 => 'Z',
        0x2128 => 'Z',
        0x212C => 'B',
        0x2130 => 'E',
        0x2131 => 'F',
        0x2133 => 'M',
        _ => c,
    }
}

pub fn fold_fancy_unicode(s: &str) -> String {
    s.chars().map(fold_fancy_char).collect()
}

pub fn is_non_music(title: &str, artist: &str) -> bool {
    let t = fold_fancy_unicode(title).trim().to_lowercase();
    let a = fold_fancy_unicode(artist).trim().to_string();
    if t.is_empty() {
        return true;
    }
    a.is_empty()
        && matches!(
            t.as_str(),
            "tiktok - make your day"
                | "tiktok"
                | "youtube"
                | "youtube shorts"
                | "facebook"
                | "instagram"
                | "twitch"
                | "netflix"
                | "google chrome"
                | "microsoft edge"
                | "firefox"
                | "advertisement"
                | "ad"
        )
}

fn is_noise(inner: &str) -> bool {
    let l = inner.to_lowercase();
    NOISE.iter().any(|w| l.split(|c: char| !c.is_alphanumeric() && c != '/').any(|t| t == *w) || (w.contains(' ') && l.contains(w)))
}

pub fn clean(title: &str, artist: &str) -> (String, String) {
    let mut artist = fold_fancy_unicode(artist).trim().to_string();
    for suffix in [" - Topic", "VEVO", " Official", "Official", " Music", " Channel"] {
        if artist.len() > suffix.len() && artist.to_lowercase().ends_with(&suffix.to_lowercase()) {
            artist.truncate(artist.len() - suffix.len());
            artist = artist.trim().to_string();
        }
    }
    let folded_title = fold_fancy_unicode(title);
    let trimmed = folded_title.trim();
    let base = trimmed.split_once('|').filter(|(l, _)| l.trim().chars().count() >= 2).map(|(l, _)| l.trim()).unwrap_or(trimmed);
    let mut t = String::new();
    let mut rest = base;
    while let Some(i) = rest.find(['(', '[']) {
        let close = if rest.as_bytes()[i] == b'(' { ')' } else { ']' };
        match rest[i + 1..].find(close) {
            Some(j) if is_noise(&rest[i + 1..i + 1 + j]) => {
                t.push_str(&rest[..i]);
                rest = &rest[i + 2 + j..];
            }
            _ => {
                t.push_str(&rest[..=i]);
                rest = &rest[i + 1..];
            }
        }
    }
    t.push_str(rest);
    let mut title = t.split_whitespace().collect::<Vec<_>>().join(" ");
    for sep in [" - ", " – ", " — "] {
        if let Some((left, right)) = title.split_once(sep) {
            let (l, r) = (left.trim().to_string(), right.trim().to_string());
            if artist.is_empty() {
                artist = l;
                title = r;
            } else {
                let (l_low, a_low) = (l.to_lowercase(), artist.to_lowercase());
                if l_low == a_low {
                    title = r;
                } else if l_low.chars().count() >= 2 && (a_low.starts_with(&l_low) || l_low.starts_with(&a_low)) {
                    title = r;
                    if a_low.starts_with(&l_low) {
                        artist = l;
                    }
                }
            }
            break;
        }
    }
    for sep in [" - ", " – "] {
        if let Some((left, right)) = title.split_once(sep) {
            if is_noise(right) {
                title = left.trim().to_string();
            }
        }
    }
    (title, artist)
}

fn query(t: &Track, with_album: bool) -> String {
    let mut q = format!("track_name={}&artist_name={}", encode(&t.title), encode(&t.artist));
    if with_album && !t.album.trim().is_empty() {
        q.push_str(&format!("&album_name={}", encode(&t.album)));
    }
    if let Some(d) = t.duration_s {
        q.push_str(&format!("&duration={d}"));
    }
    q
}

pub fn get_url(t: &Track) -> Option<String> {
    (!t.title.is_empty() && !t.artist.is_empty() && !t.album.trim().is_empty() && t.duration_s.is_some())
        .then(|| format!("{API}/get?{}", query(t, true)))
}

pub fn search_url(t: &Track) -> Option<String> {
    (!t.title.is_empty()).then(|| {
        let mut q = format!("track_name={}", encode(&t.title));
        if !t.artist.is_empty() {
            q.push_str(&format!("&artist_name={}", encode(&t.artist)));
        }
        format!("{API}/search?{q}")
    })
}

pub fn broad_search_url(t: &Track) -> Option<String> {
    if t.title.trim().is_empty() {
        return None;
    }
    let q = if t.artist.trim().is_empty() {
        t.title.trim().to_string()
    } else {
        format!("{} {}", t.artist.trim(), t.title.trim())
    };
    Some(format!("{API}/search?q={}", encode(&q)))
}

pub fn title_search_url(t: &Track) -> Option<String> {
    let title = t.title.trim();
    (title.chars().count() >= 2).then(|| format!("{API}/search?track_name={}", encode(title)))
}

fn found(o: &Json) -> Option<(Found, Option<f64>)> {
    if !matches!(o, Json::Obj(_)) {
        return None;
    }
    let s = |k: &str| o.get(k).and_then(Json::as_str).map(str::to_string).filter(|s| !s.trim().is_empty());
    let f = Found { synced: s("syncedLyrics"), plain: s("plainLyrics"), instrumental: o.get("instrumental").and_then(Json::as_bool).unwrap_or(false) };
    if f.synced.is_none() && f.plain.is_none() && !f.instrumental {
        return None;
    }
    Some((f, o.get("duration").and_then(Json::as_f64)))
}

pub fn parse_get(body: &str) -> Option<Found> {
    found(&json::parse(body)?).map(|(f, _)| f)
}

pub fn pick_search(body: &str, duration_s: Option<u32>) -> Option<Found> {
    let j = json::parse(body)?;
    let mut best: Option<(Found, (bool, i64))> = None;
    for o in j.as_arr()? {
        let Some((f, d)) = found(o) else { continue };
        let diff = match (duration_s, d) {
            (Some(want), Some(have)) => {
                let x = (have - want as f64).abs();
                if x > 8.0 {
                    continue;
                }
                (x * 1000.0) as i64
            }
            _ => 0,
        };
        let key = (f.synced.is_none(), diff);
        if best.as_ref().is_none_or(|(_, k)| key < *k) {
            best = Some((f, key));
        }
    }
    best.map(|(f, _)| f)
}

fn norm_text(s: &str) -> String {
    fold_fancy_unicode(s)
        .to_lowercase()
        .chars()
        .map(|c| if c.is_alphanumeric() || c.is_whitespace() { c } else { ' ' })
        .collect::<String>()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

fn strip_lrc_timestamps(s: &str) -> String {
    let parsed = super::lyrics::parse(s);
    parsed.lines.into_iter().map(|l| l.text).collect::<Vec<_>>().join("\n")
}

pub fn pick_search_relaxed(body: &str, duration_s: Option<u32>) -> Option<Found> {
    if let Some(f) = pick_search(body, duration_s) {
        return Some(f);
    }
    let j = json::parse(body)?;
    let mut best: Option<(Found, (bool, i64))> = None;
    for o in j.as_arr()? {
        let Some((f, d)) = found(o) else { continue };
        let diff = match (duration_s, d) {
            (Some(want), Some(have)) => {
                let x = (have - want as f64).abs();
                if x > 25.0 {
                    continue;
                }
                (x * 1000.0) as i64
            }
            _ => 0,
        };
        let key = (f.synced.is_none(), diff);
        if best.as_ref().is_none_or(|(_, k)| key < *k) {
            best = Some((f, key));
        }
    }
    best.map(|(f, _)| f)
}

pub fn pick_search_mv(body: &str, want: &Track) -> Option<Found> {
    if let Some(f) = pick_search_relaxed(body, want.duration_s) {
        return Some(f);
    }
    let want_t = norm_text(&want.title);
    if want_t.chars().count() < 3 {
        return None;
    }
    let want_a = norm_text(&want.artist);
    let j = json::parse(body)?;
    let mut best: Option<(Found, i64)> = None;
    for o in j.as_arr()? {
        let Some((f, d)) = found(o) else { continue };
        let tn = norm_text(o.get("trackName").and_then(Json::as_str).unwrap_or(""));
        if !(tn.contains(&want_t) || (tn.chars().count() >= 3 && want_t.contains(&tn))) {
            continue;
        }
        if !want_a.is_empty() {
            let an = norm_text(o.get("artistName").and_then(Json::as_str).unwrap_or(""));
            if want_a.chars().count() < 2 || an.chars().count() < 2 || (!an.contains(&want_a) && !want_a.contains(&an)) {
                continue;
            }
        }
        let plain = f.plain.or_else(|| f.synced.as_deref().map(strip_lrc_timestamps)).filter(|s| !s.trim().is_empty());
        if plain.is_none() && !f.instrumental {
            continue;
        }
        let diff = match (want.duration_s, d) {
            (Some(w), Some(h)) => ((h - w as f64).abs() * 1000.0) as i64,
            _ => 0,
        };
        let out = Found { synced: None, plain, instrumental: f.instrumental };
        if best.as_ref().is_none_or(|(_, k)| diff < *k) {
            best = Some((out, diff));
        }
    }
    best.map(|(f, _)| f)
}

pub fn pick_title_match(body: &str, want: &Track) -> Option<Found> {
    let want_t = norm_text(&want.title);
    if want_t.chars().count() < 3 {
        return None;
    }
    let j = json::parse(body)?;
    let mut best: Option<(Found, (bool, i64))> = None;
    for o in j.as_arr()? {
        let Some((f, d)) = found(o) else { continue };
        let tn = norm_text(o.get("trackName").and_then(Json::as_str).unwrap_or(""));
        let diff = match (want.duration_s, d) {
            (Some(w), Some(h)) => {
                if !(tn.contains(&want_t) || (tn.chars().count() >= 3 && want_t.contains(&tn))) {
                    continue;
                }
                let x = (h - w as f64).abs();
                if x > 20.0 {
                    continue;
                }
                (x * 1000.0) as i64
            }
            _ => {
                if tn != want_t {
                    continue;
                }
                0
            }
        };
        let key = (f.synced.is_none(), diff);
        if best.as_ref().is_none_or(|(_, k)| key < *k) {
            best = Some((f, key));
        }
    }
    best.map(|(f, _)| f)
}

pub fn cache_key(t: &Track) -> String {
    let norm = format!(
        "{}\u{1f}{}\u{1f}{}\u{1f}{}",
        t.artist.trim().to_lowercase(),
        t.title.trim().to_lowercase(),
        t.album.trim().to_lowercase(),
        t.duration_s.unwrap_or(0)
    );
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for b in norm.bytes() {
        h ^= b as u64;
        h = h.wrapping_mul(0x0000_0100_0000_01b3);
    }
    format!("{h:016x}")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tr(title: &str, artist: &str, album: &str, d: Option<u32>) -> Track {
        Track { title: title.into(), artist: artist.into(), album: album.into(), duration_s: d }
    }

    #[test]
    fn encodes_like_rfc3986() {
        assert_eq!(encode("Rock & Roll/é ~ok"), "Rock%20%26%20Roll%2F%C3%A9%20~ok");
    }

    #[test]
    fn urls_include_only_what_is_known() {
        let t = tr("Clocks", "Coldplay", "A Rush of Blood to the Head", Some(307));
        assert_eq!(
            get_url(&t).unwrap(),
            "https://lrclib.net/api/get?track_name=Clocks&artist_name=Coldplay&album_name=A%20Rush%20of%20Blood%20to%20the%20Head&duration=307"
        );
        assert_eq!(get_url(&tr("Clocks", "Coldplay", "", Some(307))), None, "tanpa album: pakai pencarian");
        assert_eq!(search_url(&tr("Clocks", "Coldplay", "", None)).unwrap(), "https://lrclib.net/api/search?track_name=Clocks&artist_name=Coldplay");
        assert_eq!(search_url(&tr("", "Coldplay", "", None)), None);
    }

    #[test]
    fn cleans_streaming_titles() {
        assert_eq!(clean("Coldplay - Clocks (Official Video)", ""), ("Clocks".into(), "Coldplay".into()));
        assert_eq!(clean("Coldplay - Clocks [Lyrics]", "Coldplay"), ("Clocks".into(), "Coldplay".into()));
        assert_eq!(clean("Clocks", "Coldplay - Topic"), ("Clocks".into(), "Coldplay".into()));
        assert_eq!(clean("Clocks", "ColdplayVEVO"), ("Clocks".into(), "Coldplay".into()));
        assert_eq!(clean("Here Comes the Sun - Remastered 2009", "The Beatles"), ("Here Comes the Sun".into(), "The Beatles".into()));
        assert_eq!(clean("Stay (feat. Justin Bieber)", "The Kid LAROI"), ("Stay (feat. Justin Bieber)".into(), "The Kid LAROI".into()));
        assert_eq!(clean("Anti-Hero", "Taylor Swift"), ("Anti-Hero".into(), "Taylor Swift".into()));
    }

    #[test]
    fn reads_get_and_picks_the_best_search_result() {
        let one = r#"{"id":1,"trackName":"Clocks","duration":307.0,"instrumental":false,"plainLyrics":"Lights go out","syncedLyrics":"[00:10.00]Lights go out"}"#;
        let f = parse_get(one).unwrap();
        assert_eq!(f.text(), "[00:10.00]Lights go out");
        let many = r#"[
            {"duration":200.0,"plainLyrics":"wrong song","syncedLyrics":"[00:01.00]wrong"},
            {"duration":309.0,"plainLyrics":"plain only","syncedLyrics":null},
            {"duration":306.0,"plainLyrics":"p","syncedLyrics":"[00:02.00]synced"},
            {"duration":307.0,"plainLyrics":null,"syncedLyrics":null,"instrumental":false}
        ]"#;
        assert_eq!(pick_search(many, Some(307)).unwrap().text(), "[00:02.00]synced");
        assert_eq!(pick_search(r#"[{"duration":200.0,"plainLyrics":"x"}]"#, Some(307)), None, "durasi terlalu jauh");
        let inst = parse_get(r#"{"instrumental":true,"plainLyrics":null,"syncedLyrics":null}"#).unwrap();
        assert_eq!(inst.text(), "");
        assert_eq!(parse_get(r#"{"code":404,"name":"TrackNotFound"}"#), None);
    }

    #[test]
    fn cleans_vietnamese_youtube_titles_and_builds_broad_search() {
        assert_eq!(
            clean("Hương Tràm - Ngốc 2 (Official MV)", "Hương Tràm Official"),
            ("Ngốc 2".into(), "Hương Tràm".into())
        );
        assert_eq!(
            clean("JEY B - TRỞ THÀNH NGƯỜI LẠ | OFFICIAL MV", "Jey B"),
            ("TRỞ THÀNH NGƯỜI LẠ".into(), "Jey B".into())
        );
        let t = tr("Ngốc 2", "Hương Tràm", "", Some(301));
        assert_eq!(
            broad_search_url(&t).unwrap(),
            "https://lrclib.net/api/search?q=H%C6%B0%C6%A1ng%20Tr%C3%A0m%20Ng%E1%BB%91c%202"
        );
        let loose = r#"[{"duration":312.0,"plainLyrics":"plain fallback","syncedLyrics":null}]"#;
        assert_eq!(pick_search(loose, Some(301)), None);
        assert_eq!(pick_search_relaxed(loose, Some(301)).unwrap().text(), "plain fallback");
    }

    #[test]
    fn folds_mathematical_unicode_handles_mv_and_skips_non_music() {
        assert_eq!(
            clean("DICKSON - TÌNH YÊU KHÔNG THỂ PHÁ VỠ", "𝐷𝐼𝐶𝐾𝑆𝑂𝑁 𝑁𝐺𝑈𝑌𝐸𝑁"),
            ("TÌNH YÊU KHÔNG THỂ PHÁ VỠ".into(), "DICKSON".into())
        );
        assert_eq!(
            clean("HƯƠNG TRÀM - NGỐC 2 (Official MV)", "Hương Tràm Official"),
            ("NGỐC 2".into(), "Hương Tràm".into())
        );
        assert!(is_non_music("TikTok - Make Your Day", ""));
        assert!(!is_non_music("Clocks", "Coldplay"));
        let mv_body = r#"[{"trackName":"Hãy Để Em Quên (Ngốc 2)","artistName":"Hương Tràm","duration":301.0,"syncedLyrics":"[00:10.00]Mưa buồn","plainLyrics":"Mưa buồn"}]"#;
        let want = tr("Ngốc 2", "Hương Tràm", "", Some(440));
        let found = pick_search_mv(mv_body, &want).unwrap();
        assert_eq!(found.synced, None);
        assert_eq!(found.plain.as_deref(), Some("Mưa buồn"));
    }

    #[test]
    fn cache_key_is_stable_and_case_insensitive() {
        let a = cache_key(&tr("Clocks", "Coldplay", "X", Some(307)));
        assert_eq!(a, cache_key(&tr(" clocks ", "COLDPLAY", "x", Some(307))));
        assert_ne!(a, cache_key(&tr("Clocks", "Coldplay", "X", Some(308))));
        assert_eq!(a.len(), 16);
    }
}
