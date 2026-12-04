//! The mascot's custom lines: text of the user's own, said by one of their
//! Azure voices or local voices, made once and kept as Ogg Opus in the app's
//! folder (`mascot-lines/<id>.opus`, listed in `mascot-lines.json`). Each is
//! given to some of the mascots, who then say it as well as their own lines
//! (`crate::mascot`). Made, heard and deleted in the "Custom lines" window
//! (⚙ Settings › Mascot).

use super::goal_sound::{self, Voice};
use super::tts::{audio, azure, key, local, opus};
use crate::mascot::Mascot;
use crate::palette;
use eframe::egui::{self, RichText};
use hanstat::settings::MascotDesign;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::mpsc::{Receiver, TryRecvError};

/// The longest line: the speech bubble wraps it, and a mascot's own lines
/// are 3 s or less.
pub(crate) const MAX_CHARS: usize = 50;

/// A line of the user's own.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub(crate) struct MascotLine {
    /// Its clip's name.
    pub id: String,
    pub text: String,
    /// `azure:<ShortName>`, `designed:<id>` or `speaker:<id>`.
    pub voice: String,
    /// The voice as it was listed when the line was made.
    pub voice_label: String,
    /// Seconds of its clip.
    pub secs: f64,
    /// Who says it.
    pub mascots: Vec<MascotDesign>,
}

impl MascotLine {
    /// Its Ogg Opus clip.
    pub(crate) fn clip(&self) -> PathBuf {
        clips_dir().join(format!("{}.opus", self.id))
    }
}

#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
struct Store {
    /// Newest first.
    lines: Vec<MascotLine>,
    /// The voice chosen last, chosen again next time.
    last_voice: Option<String>,
}

fn store_path() -> PathBuf {
    hanstat::models::app_dir().join("mascot-lines.json")
}

fn clips_dir() -> PathBuf {
    hanstat::models::app_dir().join("mascot-lines")
}

fn load_from(path: &Path) -> Store {
    hanstat::saver::load_json(path).unwrap_or_default()
}

fn save_to(path: &Path, store: &Store) -> Result<(), String> {
    hanstat::saver::write(path, serde_json::to_vec_pretty(store).unwrap())
}

/// The lines made so far (none in tests).
pub(crate) fn load() -> Vec<MascotLine> {
    if cfg!(test) {
        return Vec::new();
    }
    load_from(&store_path()).lines
}

/// Play a line's clip, read and decoded off the UI thread. Tests play none.
pub(crate) fn say_file(path: PathBuf) -> Arc<Voice> {
    if cfg!(test) {
        return Arc::default();
    }
    goal_sound::say(move || {
        hanstat::saver::read(&path)
            .ok()
            .and_then(|b| opus::decode(b).ok())
            .unwrap_or_default()
    })
}

/// `pcm` from 40 ms before the voice to 120 ms after it, as the mascot's own
/// lines are cut.
fn trim(pcm: &[i16], rate: u32) -> &[i16] {
    let rate = rate as usize;
    let loud = |x: &i16| x.unsigned_abs() > 200;
    let (Some(a), Some(z)) = (pcm.iter().position(loud), pcm.iter().rposition(loud)) else {
        return pcm;
    };
    let end = (z + rate * 120 / 1000).min(pcm.len());
    &pcm[a.saturating_sub(rate * 40 / 1000)..end]
}

/// Samples at `rate` as 16-bit samples at [`opus::RATE`].
fn to_clip_pcm(pcm: &[f32], rate: u32) -> Vec<i16> {
    let pcm = if rate == opus::RATE {
        pcm.to_vec()
    } else {
        audio::resample(pcm, rate, opus::RATE)
    };
    pcm.iter()
        .map(|x| (x * 32767.0).round().clamp(-32768.0, 32767.0) as i16)
        .collect()
}

/// What makes a line: an Azure voice, or a local one with its settings.
enum Maker {
    Azure {
        region: String,
        key: String,
        voice: String,
    },
    Local(local::LocalSettings),
}

/// `text` said by `maker`: its samples at [`opus::RATE`], trimmed.
fn say_text(text: &str, maker: &Maker) -> Result<Vec<i16>, String> {
    let pcm = match maker {
        Maker::Azure { region, key, voice } => {
            let mp3 = azure::Azure::new(region, key)
                .synth(text, voice, 0)
                .map_err(|e| e.to_string())?;
            let (pcm, rate) = audio::decode_mp3(mp3)?;
            to_clip_pcm(&pcm, rate)
        }
        Maker::Local(s) => local::preview(text, s)?,
    };
    let pcm = trim(&pcm, opus::RATE);
    if pcm.is_empty() {
        return Err("The voice said nothing.".into());
    }
    Ok(pcm.to_vec())
}

/// A new clip's name: different for every line made.
fn new_id(text: &str, voice: &str) -> String {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    let seed = format!("{nanos}\u{1}{voice}\u{1}{text}");
    format!("{:016x}", hanstat::dict::xxh64::xxh64(seed.as_bytes(), 0))
}

/// Make a line and save its clip.
fn make(
    text: String,
    voice: String,
    voice_label: String,
    mascots: Vec<MascotDesign>,
    maker: Maker,
) -> Result<MascotLine, String> {
    let pcm = say_text(&text, &maker)?;
    let secs = pcm.len() as f64 / f64::from(opus::RATE);
    let ogg = opus::encode(&pcm)?;
    let line = MascotLine {
        id: new_id(&text, &voice),
        text,
        voice,
        voice_label,
        secs,
        mascots,
    };
    std::fs::create_dir_all(clips_dir()).map_err(|e| format!("The line can't be saved: {e}"))?;
    hanstat::saver::write(&line.clip(), ogg)
        .map_err(|e| format!("The line can't be saved: {e}"))?;
    Ok(line)
}

/// What is needed to list and use the voices, looked up when the window
/// opens: read aloud's Azure region and key, and its local voice settings.
struct Voices {
    /// Region and key, when both are set.
    azure: Option<(String, String)>,
    /// Azure's Chinese voices, or why there are none.
    azure_voices: Result<Vec<azure::Voice>, String>,
    /// Read aloud's local voice settings, whose sampling a line uses.
    local_base: local::LocalSettings,
    /// (id, label): designed voices, then the built-in speakers.
    local: Vec<(String, String)>,
}

/// Look the voices up (slow: reads the key, may ask Azure for its list).
fn find_voices(refresh: bool) -> Voices {
    let tts = super::Settings::load()
        .tts
        .for_language(super::tts::VoiceSlot::Simplified);
    let region = tts.region.trim().to_owned();
    let key = key::load();
    let azure = match &key {
        Ok(Some(k)) if azure::valid_region(&region) => Some((region.clone(), k.clone())),
        _ => None,
    };
    let azure_voices = match (&azure, key) {
        (Some((region, key)), _) => super::tts::azure_voices(region, key, refresh, false),
        (None, Err(e)) => Err(e),
        (None, Ok(_)) => Err(
            "Add your Azure Speech key and region under Read aloud (in the reader) to use Azure voices."
                .into(),
        ),
    };
    Voices {
        azure,
        azure_voices,
        local_base: tts.local,
        local: goal_sound::voices(),
    }
}

enum Looked {
    Not,
    Looking(Receiver<Voices>),
    Found(Box<Voices>),
}

/// The "Custom lines" window.
pub(crate) struct MascotLines {
    pub(crate) open: bool,
    /// Newest first, as saved.
    lines: Vec<MascotLine>,
    loaded: bool,
    voices: Looked,
    /// The new line: its voice, text and mascots.
    voice: Option<String>,
    text: String,
    mascots: Vec<MascotDesign>,
    /// The line being made.
    job: Option<Receiver<Result<MascotLine, String>>>,
    error: Option<String>,
    /// The line whose delete button was pressed, asking to be sure.
    deleting: Option<String>,
    /// What is being heard now.
    playing: Option<(String, Arc<Voice>)>,
}

impl MascotLines {
    /// With the lines saved so far.
    pub(crate) fn new(lines: Vec<MascotLine>) -> Self {
        MascotLines {
            open: false,
            lines,
            loaded: false,
            voices: Looked::Not,
            voice: None,
            text: String::new(),
            mascots: Vec::new(),
            job: None,
            error: None,
            deleting: None,
            playing: None,
        }
    }

    pub(crate) fn lines(&self) -> &[MascotLine] {
        &self.lines
    }

    /// Open the window, with `current` as the new line's mascot.
    pub(crate) fn open(&mut self, current: MascotDesign) {
        self.open = true;
        if self.mascots.is_empty() {
            self.mascots = vec![current];
        }
    }

    fn save(&mut self) {
        if cfg!(test) {
            return;
        }
        let store = Store {
            lines: self.lines.clone(),
            last_voice: self.voice.clone(),
        };
        if let Err(e) = save_to(&store_path(), &store) {
            self.error = Some(e);
        }
    }

    fn look_for_voices(&mut self, ctx: &egui::Context, refresh: bool) {
        let ctx = ctx.clone();
        self.voices = Looked::Looking(local::spawn(
            "mascot-voices",
            Arc::new(move || ctx.request_repaint()),
            move || find_voices(refresh),
        ));
    }

    fn play(&mut self, line: &MascotLine) {
        self.stop();
        self.playing = Some((line.id.clone(), say_file(line.clip())));
    }

    fn stop(&mut self) {
        if let Some((_, v)) = self.playing.take() {
            v.stop();
        }
    }

    /// The label of voice `id`, as listed now.
    fn voice_label(&self, id: &str) -> Option<String> {
        let Looked::Found(v) = &self.voices else {
            return None;
        };
        if let Some(name) = id.strip_prefix("azure:") {
            let list = v.azure_voices.as_ref().ok()?;
            return list
                .iter()
                .find(|x| x.short_name == name)
                .map(azure::Voice::label);
        }
        v.local
            .iter()
            .find(|(i, _)| i == id)
            .map(|(_, l)| l.clone())
    }

    /// Once a frame. `true` when the lines changed (the mascot is to be
    /// told).
    pub(crate) fn show(&mut self, ctx: &egui::Context, mascot: &mut Mascot) -> bool {
        let mut changed = false;
        if let Some(rx) = &self.job {
            match rx.try_recv() {
                Ok(Ok(line)) => {
                    self.job = None;
                    self.error = None;
                    self.text.clear();
                    self.play(&line);
                    self.lines.insert(0, line);
                    self.save();
                    changed = true;
                }
                Ok(Err(e)) => {
                    self.job = None;
                    self.error = Some(e);
                }
                Err(TryRecvError::Disconnected) => {
                    self.job = None;
                    self.error = Some("Making the line stopped.".into());
                }
                Err(TryRecvError::Empty) => {}
            }
        }
        if let Looked::Looking(rx) = &self.voices
            && let Ok(v) = rx.try_recv()
        {
            self.voices = Looked::Found(Box::new(v));
        }
        if !self.open {
            if self.playing.is_some() {
                self.stop();
            }
            return changed;
        }
        if !self.loaded {
            self.loaded = true;
            if !cfg!(test) {
                let store = load_from(&store_path());
                if self.voice.is_none() {
                    self.voice = store.last_voice;
                }
            }
        }
        if matches!(self.voices, Looked::Not) {
            self.look_for_voices(ctx, false);
        }
        if self.playing.as_ref().is_some_and(|(_, v)| v.done()) {
            self.playing = None;
        }

        let mut open = self.open;
        let max_inner = palette::popup_max_inner(ctx, palette::popup_bounds(ctx));
        palette::popup_window(ctx, "Custom lines")
            .id(egui::Id::unique("mascot-custom-lines"))
            .open(&mut open)
            .default_width(620.0_f32.min(max_inner.x))
            .min_width(palette::text_min_width(ctx, 420.0, max_inner.x))
            .default_height((max_inner.y * 0.8).min(640.0))
            .show(ctx, |ui| {
                self.new_line_ui(ui, mascot);
                ui.separator();
                changed |= self.list_ui(ui, mascot);
            });
        self.open = open;
        if !open {
            self.deleting = None;
        }
        changed
    }

    /// The voice list, the text, the mascots and Make.
    fn new_line_ui(&mut self, ui: &mut egui::Ui, mascot: &mut Mascot) {
        let f = palette::cat();
        ui.strong("New line");
        egui::Grid::new("mascot-new-line")
            .num_columns(2)
            .spacing([12.0, 8.0])
            .show(ui, |ui| {
                ui.label("Voice");
                ui.horizontal(|ui| {
                    self.voice_choice(ui);
                    if ui
                        .small_button(crate::icons::glyph(
                            ui.ctx(),
                            crate::icons::ARROW_CLOCKWISE,
                            false,
                        ))
                        .on_hover_text("Look for the voices again")
                        .clicked()
                    {
                        self.look_for_voices(ui.ctx(), true);
                    }
                });
                ui.end_row();

                ui.label("Says");
                ui.horizontal(|ui| {
                    let width = (ui.available_width() - 48.0).max(200.0);
                    ui.add(
                        egui::TextEdit::singleline(&mut self.text)
                            .char_limit(MAX_CHARS)
                            .hint_text("你今天读了好多！")
                            .desired_width(width),
                    );
                    ui.label(
                        RichText::new(format!("{}/{MAX_CHARS}", self.text.chars().count()))
                            .weak()
                            .small(),
                    );
                });
                ui.end_row();

                ui.label("Said by");
                ui.vertical(|ui| {
                    mascot.multi_picker(ui, &mut self.mascots);
                });
                ui.end_row();
            });

        let making = self.job.is_some();
        let voice = self.voice.clone().filter(|v| self.voice_label(v).is_some());
        let maker = voice.as_deref().and_then(|v| self.maker(v));
        let why_not = if making {
            Some("Making…")
        } else if voice.is_none() || maker.is_none() {
            Some("Choose a voice")
        } else if self.text.trim().is_empty() {
            Some("Write what is said")
        } else if self.mascots.is_empty() {
            Some("Choose at least one mascot")
        } else {
            None
        };
        ui.horizontal(|ui| {
            let button = ui
                .add_enabled(why_not.is_none(), egui::Button::new("Make"))
                .on_hover_text(
                    "Have the voice say it; it is kept and the chosen mascots say it from now on",
                )
                .on_disabled_hover_text(why_not.unwrap_or_default());
            if button.clicked()
                && let (Some(voice), Some(maker)) = (voice, maker)
            {
                let text = self.text.trim().to_owned();
                let label = self.voice_label(&voice).unwrap_or_default();
                let mascots = self.mascots.clone();
                let ctx = ui.ctx().clone();
                self.error = None;
                self.save();
                self.job = Some(local::spawn(
                    "mascot-line",
                    Arc::new(move || ctx.request_repaint()),
                    move || make(text, voice, label, mascots, maker),
                ));
            }
            if making {
                ui.spinner();
                let note = if self
                    .voice
                    .as_deref()
                    .is_some_and(|v| v.starts_with("azure:"))
                {
                    "Asking Azure…"
                } else {
                    "Making… the local voice model loads first."
                };
                ui.label(RichText::new(note).weak().small());
            } else if let Some(e) = &self.error {
                ui.label(RichText::new(e).color(f.red).small());
            }
        });
    }

    /// What makes a line in voice `id`, with what was looked up.
    fn maker(&self, id: &str) -> Option<Maker> {
        let Looked::Found(v) = &self.voices else {
            return None;
        };
        if let Some(name) = id.strip_prefix("azure:") {
            let (region, key) = v.azure.clone()?;
            return Some(Maker::Azure {
                region,
                key,
                voice: name.to_owned(),
            });
        }
        goal_sound::voice_settings(id, &v.local_base).map(Maker::Local)
    }

    fn voice_choice(&mut self, ui: &mut egui::Ui) {
        let shown = match &self.voice {
            None => "Choose a voice".to_owned(),
            Some(id) => self.voice_label(id).unwrap_or_else(|| match &self.voices {
                Looked::Found(_) => "A voice no longer here".to_owned(),
                _ => "Looking for the voices…".to_owned(),
            }),
        };
        let mut chosen = None;
        egui::ComboBox::from_id_salt("mascot-line-voice")
            .selected_text(shown)
            .width(300.0)
            .height(420.0)
            .show_ui(ui, |ui| {
                let Looked::Found(v) = &self.voices else {
                    ui.label("Looking for the voices…");
                    return;
                };
                let current = self.voice.as_deref();
                ui.label(RichText::new("Azure").strong());
                match &v.azure_voices {
                    Ok(list) => {
                        let mut group = "";
                        for x in list {
                            if x.locale_name != group {
                                group = &x.locale_name;
                                ui.label(RichText::new(group).small().weak());
                            }
                            let id = format!("azure:{}", x.short_name);
                            if ui
                                .selectable_label(current == Some(id.as_str()), x.label())
                                .clicked()
                            {
                                chosen = Some(id);
                            }
                        }
                    }
                    Err(e) => {
                        ui.label(RichText::new(e).weak().small());
                    }
                }
                ui.separator();
                ui.label(RichText::new("On this computer").strong());
                if v.local.is_empty() {
                    ui.label(
                        RichText::new(
                            "Download the local voice under Read aloud (in the reader) to use it, and design voices there.",
                        )
                        .weak()
                        .small(),
                    );
                }
                for (id, label) in &v.local {
                    if ui
                        .selectable_label(current == Some(id.as_str()), label)
                        .clicked()
                    {
                        chosen = Some(id.clone());
                    }
                }
            });
        if let Some(id) = chosen {
            self.voice = Some(id);
        }
    }

    /// The lines made: hear, give to other mascots, delete.
    fn list_ui(&mut self, ui: &mut egui::Ui, mascot: &mut Mascot) -> bool {
        let f = palette::cat();
        ui.strong(format!("Your lines ({})", self.lines.len()));
        if self.lines.is_empty() {
            ui.label(
                RichText::new("None yet. A line made above shows here.")
                    .weak()
                    .small(),
            );
            return false;
        }
        let mut changed = false;
        let mut play = None;
        let mut stop = false;
        let mut delete = None;
        for i in 0..self.lines.len() {
            let line = &mut self.lines[i];
            ui.add_space(4.0);
            ui.push_id(&line.id, |ui| {
                ui.horizontal(|ui| {
                    let heard = self.playing.as_ref().is_some_and(|(id, _)| *id == line.id);
                    let (icon, tip, name) = if heard {
                        (crate::icons::STOP, "Stop", "Stop line")
                    } else {
                        (crate::icons::PLAY, "Hear it", "Play line")
                    };
                    let r = ui
                        .button(crate::icons::glyph(ui.ctx(), icon, true))
                        .on_hover_text(tip);
                    r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, name));
                    if r.clicked() {
                        if heard {
                            stop = true;
                        } else {
                            play = Some(i);
                        }
                    }
                    ui.add(egui::Label::new(RichText::new(&line.text).size(16.0)).wrap());
                });
                ui.horizontal(|ui| {
                    ui.add_space(30.0);
                    ui.label(
                        RichText::new(format!("{} · {:.1} s", line.voice_label, line.secs))
                            .weak()
                            .small(),
                    );
                    let said_by = match line.mascots.len() {
                        0 => "No mascot".to_owned(),
                        1 => line.mascots[0].label().to_owned(),
                        n => format!("{n} mascots"),
                    };
                    ui.menu_button(said_by, |ui| {
                        ui.set_max_width(340.0);
                        ui.label(RichText::new("Said by").weak().small());
                        if mascot.multi_picker(ui, &mut line.mascots) {
                            changed = true;
                        }
                    })
                    .response
                    .on_hover_text("Which mascots say it");
                    if self.deleting.as_deref() == Some(line.id.as_str()) {
                        ui.label(RichText::new("Delete this line?").color(f.red).small());
                        if ui.button("Delete").clicked() {
                            delete = Some(i);
                        }
                        if ui.button("Cancel").clicked() {
                            self.deleting = None;
                        }
                    } else {
                        let r = ui
                            .button(crate::icons::glyph(ui.ctx(), crate::icons::TRASH, false))
                            .on_hover_text("Delete this line");
                        r.widget_info(|| {
                            egui::WidgetInfo::labeled(egui::Role::Button, true, "Delete line")
                        });
                        if r.clicked() {
                            self.deleting = Some(line.id.clone());
                        }
                    }
                });
            });
        }
        if stop {
            self.stop();
        }
        if let Some(i) = play {
            let line = self.lines[i].clone();
            self.play(&line);
        }
        if let Some(i) = delete {
            let line = self.lines.remove(i);
            if self.playing.as_ref().is_some_and(|(id, _)| *id == line.id) {
                self.stop();
            }
            self.deleting = None;
            if !cfg!(test) {
                let _ = std::fs::remove_file(line.clip());
            }
            changed = true;
        }
        if changed {
            self.save();
        }
        changed
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn silence_is_cut_but_a_little_kept() {
        let rate = opus::RATE;
        let ms = |n: usize| rate as usize * n / 1000;
        let mut pcm = vec![0i16; ms(500)];
        pcm.extend(std::iter::repeat_n(5000i16, ms(300)));
        pcm.extend(vec![0i16; ms(700)]);
        let cut = trim(&pcm, rate);
        assert_eq!(cut.len(), ms(40) + ms(300) - 1 + ms(120));
        assert_eq!(trim(&[0i16; 100], rate).len(), 100, "all quiet: kept");
    }

    #[test]
    fn azure_audio_becomes_clip_samples() {
        let pcm = vec![0.5f32; 480];
        let out = to_clip_pcm(&pcm, 48_000);
        assert!((239..=241).contains(&out.len()), "{}", out.len());
        assert!(out.iter().all(|&x| (16_380..=16_386).contains(&x)));
        assert_eq!(to_clip_pcm(&[2.0, -2.0], opus::RATE), [32767, -32768]);
    }

    #[test]
    fn lines_are_kept_and_read_back() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("mascot-lines.json");
        assert!(load_from(&path).lines.is_empty());
        let line = MascotLine {
            id: new_id("加油", "azure:zh-CN-XiaoxiaoNeural"),
            text: "加油".into(),
            voice: "azure:zh-CN-XiaoxiaoNeural".into(),
            voice_label: "晓晓 Xiaoxiao".into(),
            secs: 1.2,
            mascots: vec![MascotDesign::Design2, MascotDesign::Design9],
        };
        let store = Store {
            lines: vec![line.clone()],
            last_voice: Some(line.voice.clone()),
        };
        save_to(&path, &store).unwrap();
        let back = load_from(&path);
        assert_eq!(back.lines, vec![line.clone()]);
        assert_eq!(back.last_voice.as_deref(), Some(line.voice.as_str()));
        assert!(line.clip().ends_with(format!("{}.opus", line.id)));
        assert_ne!(new_id("加油", "a"), new_id("加油", "b"));
    }
}
