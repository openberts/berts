//! Playing the game's Bink videos full screen, with their
//! sound: a campaign's video missions, and those a map's triggers play over
//! the match. What was already playing pauses until it ends, and the pointer
//! is hidden. Esc stops a campaign's video, which counts as its end; over a
//! match it can't be stopped, and keys go on reaching the match, but clicks
//! don't.
//!
//! Videos can also play round and round into a picture, for a menu to
//! show.

use std::io::Cursor;
use std::time::Duration;

use bevy::asset::RenderAssetUsages;
use bevy::audio::Volume;
use bevy::input::InputSystems;
use bevy::input::keyboard::KeyboardInput;
use bevy::input::mouse::AccumulatedMouseScroll;
use bevy::picking::hover::Hovered;
use bevy::prelude::*;
use bevy::render::render_resource::{Extent3d, TextureDimension, TextureFormat};
use bevy::window::{CursorOptions, PrimaryWindow};
use data::AudioCategory;
use debink::codec::{Demuxer, Packets};
use sim::{Command, Scripted};

use crate::sound::{Held, Volumes};
use crate::{Data, Local, Orders, PerMatch, Screen, Sim};

pub struct VideoPlugin;

impl Plugin for VideoPlugin {
    fn build(&self, app: &mut App) {
        app.init_per_match::<Seen>()
            .add_systems(PreUpdate, hold_input.after(InputSystems))
            .add_observer(release)
            .add_systems(Update, (show, show_loops, shape, hide_pointer))
            .add_systems(Update, play_from_triggers.run_if(in_state(Screen::Match)));
    }
}

/// A video's own sound, which another video starting doesn't pause.
#[derive(Component)]
struct VideoSound;

/// A video read from the game's archives.
type Video = debink::Video<Cursor<Vec<u8>>>;

/// What happens once a video ends.
type Then = Box<dyn FnOnce(&mut World) + Send + Sync>;

/// A video playing.
#[derive(Component)]
pub(crate) struct Playing {
    path: String,
    video: Video,
    /// The real time it started.
    started: Option<Duration>,
    image: Handle<Image>,
    sound: Option<Entity>,
    over_match: bool,
    /// What it paused.
    held: Vec<Entity>,
    stopped: bool,
    then: Option<Then>,
}

/// Plays the video at `path`, then runs `then`. A video that can't be read
/// ends at once. Played over the match, it stops when the match ends, and
/// `then` never runs.
pub(crate) fn play(
    world: &mut World,
    path: &str,
    over_match: bool,
    then: impl FnOnce(&mut World) + Send + Sync + 'static,
) {
    match start(world, path, over_match, Box::new(then)) {
        Ok(()) => info!("{path}: playing"),
        Err((e, then)) => {
            warn!("{path}: {e}");
            then(world);
        }
    }
}

fn start(
    world: &mut World,
    path: &str,
    over_match: bool,
    then: Then,
) -> Result<(), (String, Then)> {
    let name = archive_name(path);
    let Some(data) = world.resource::<Data>().0.read(&name) else {
        return Err(("can't be read".into(), then));
    };
    let mut video = match open(data) {
        Ok(video) => video,
        Err(e) => return Err((e.to_string(), then)),
    };
    let sound = sound(&mut video, path);
    let header = video.header();
    let image = world.resource_mut::<Assets<Image>>().add(blank(header));
    let aspect = header.width as f32 / header.height as f32;

    let mut playing =
        world.query_filtered::<(Entity, &AudioSink), (Without<Held>, Without<VideoSound>)>();
    let held: Vec<Entity> = playing
        .iter(world)
        .filter(|(_, sink)| !sink.is_paused())
        .map(|(e, sink)| {
            sink.pause();
            e
        })
        .collect();
    for &e in &held {
        world.entity_mut(e).insert(Held);
    }
    if !held.is_empty() {
        debug!("{path}: {} sounds paused", held.len());
    }

    let loudness = world.resource::<Volumes>().of(AudioCategory::Music);
    let sound = sound.map(|wav| {
        let source = world
            .resource_mut::<Assets<AudioSource>>()
            .add(AudioSource { bytes: wav.into() });
        let mut e = world.spawn((
            VideoSound,
            AudioPlayer::new(source),
            PlaybackSettings::ONCE.with_volume(Volume::Linear(loudness)),
        ));
        if over_match {
            e.insert(DespawnOnExit(Screen::Match));
        }
        e.id()
    });

    let mut screen = world.spawn((
        Node {
            position_type: PositionType::Absolute,
            width: percent(100),
            height: percent(100),
            justify_content: JustifyContent::Center,
            align_items: AlignItems::Center,
            ..default()
        },
        BackgroundColor(Color::BLACK),
        crate::ui::Covers,
        Hovered::default(),
        GlobalZIndex(match over_match {
            true => crate::ui::layer::MATCH_VIDEO,
            false => crate::ui::layer::VIDEO,
        }),
        Playing {
            path: path.to_string(),
            video,
            started: None,
            image: image.clone(),
            sound,
            over_match,
            held,
            stopped: false,
            then: Some(then),
        },
    ));
    if over_match {
        screen.insert(DespawnOnExit(Screen::Match));
    }
    let screen = screen.id();
    // At its own shape, as large as the window allows.
    world.spawn((
        ChildOf(screen),
        ImageNode::new(image),
        Node {
            max_width: percent(100),
            max_height: percent(100),
            width: percent(100),
            aspect_ratio: Some(aspect),
            ..default()
        },
    ));
    Ok(())
}

/// Videos drawn into a picture one after another, round and round, each
/// with its sound, such as those a menu shows behind its content. They
/// stand still while a video plays full screen.
#[derive(Component)]
pub(crate) struct Looping {
    /// By archive path, in the order they play.
    paths: Vec<String>,
    /// Which plays now.
    at: usize,
    pass: Option<Pass>,
    /// Whether a round of the list found none that plays.
    dead: bool,
    pub(crate) image: Handle<Image>,
}

/// One video's play through.
struct Pass {
    video: Video,
    /// How long it's played.
    played: Duration,
    sound: Option<Entity>,
}

impl Looping {
    /// `paths` played from the one at `first`.
    pub(crate) fn new(paths: Vec<String>, first: usize, images: &mut Assets<Image>) -> Self {
        Looping {
            at: first.min(paths.len().saturating_sub(1)),
            paths,
            pass: None,
            dead: false,
            image: images.add(Image::default()),
        }
    }
}

/// Draws each looping video's frame for the time, going on to the next
/// once one's played out.
#[allow(clippy::too_many_arguments)]
fn show_loops(
    mut loops: Query<(Entity, &mut Looping)>,
    full_screen: Query<(), With<Playing>>,
    time: Res<Time<Real>>,
    data: Res<Data>,
    volumes: Res<Volumes>,
    mut images: ResMut<Assets<Image>>,
    mut sounds: ResMut<Assets<AudioSource>>,
    mut commands: Commands,
) {
    if !full_screen.is_empty() {
        return;
    }
    for (e, mut l) in &mut loops {
        let l = &mut *l;
        if l.dead {
            continue;
        }
        // Once its last frame has had its time.
        let ended = (l.pass.as_ref()).is_some_and(|p| p.played >= p.video.header().duration());
        if ended {
            if let Some(sound) = l.pass.take().and_then(|p| p.sound) {
                commands.entity(sound).try_despawn();
            }
            l.at = (l.at + 1) % l.paths.len();
        }
        if l.pass.is_none() {
            // Tried once round the list for one that plays.
            for _ in 0..l.paths.len() {
                let path = &l.paths[l.at];
                l.pass = begin(&data.0, path, &l.image, &mut images);
                if l.pass.is_some() {
                    break;
                }
                l.at = (l.at + 1) % l.paths.len();
            }
            let Some(pass) = &mut l.pass else {
                l.dead = true;
                continue;
            };
            let path = &l.paths[l.at];
            if let Some(wav) = sound(&mut pass.video, path) {
                let loudness = volumes.of(AudioCategory::Music);
                let source = sounds.add(AudioSource { bytes: wav.into() });
                let sound = commands.spawn((
                    ChildOf(e),
                    AudioPlayer::new(source),
                    PlaybackSettings::ONCE.with_volume(Volume::Linear(loudness)),
                ));
                pass.sound = Some(sound.id());
            }
        }
        let path = &l.paths[l.at];
        let Some(pass) = &mut l.pass else {
            continue;
        };
        pass.played += time.delta();
        draw(&mut pass.video, pass.played, path, &l.image, &mut images);
    }
}

/// A picture of a [`Looping`]'s, kept at the shape of the video it shows.
#[derive(Component)]
#[require(ImageNode)]
pub(crate) struct Shaped;

fn shape(mut pictures: Query<(&ImageNode, &mut Node), With<Shaped>>, images: Res<Assets<Image>>) {
    for (picture, mut node) in &mut pictures {
        let Some(size) = images.get(&picture.image).map(|i| i.size_f32()) else {
            continue;
        };
        let aspect = Some(size.x / size.y);
        if size.y > 0.0 && node.aspect_ratio != aspect {
            node.aspect_ratio = aspect;
        }
    }
}

/// Starts playing the video at `path` into `image`, sized to it, or
/// `None` if it can't be read.
fn begin(
    game: &data::GameData,
    path: &str,
    image: &Handle<Image>,
    images: &mut Assets<Image>,
) -> Option<Pass> {
    let video = match game.read(&archive_name(path)).map(open) {
        Some(Ok(video)) => video,
        Some(Err(e)) => {
            warn!("{path}: {e}");
            return None;
        }
        None => {
            warn!("{path}: can't be read");
            return None;
        }
    };
    let header = video.header();
    if header.frame_count == 0 {
        return None;
    }
    let fits =
        (images.get(image)).is_some_and(|i| i.size() == UVec2::new(header.width, header.height));
    if !fits {
        _ = images.insert(image, blank(header));
    }
    debug!("{path}: looping");
    Some(Pass {
        video,
        played: Duration::ZERO,
        sound: None,
    })
}

/// A path as the archives name it.
fn archive_name(path: &str) -> String {
    path.trim()
        .trim_start_matches(['/', '\\'])
        .replace('\\', "/")
}

/// Reads a video to show. Its sound is played apart, from [`sound`].
///
/// One that's been cut short is an error: it would stand still from there
/// until its time was up, and over a match nothing could stop it.
fn open(data: Vec<u8>) -> debink::Result<Video> {
    let mut demuxer = Demuxer::new(Cursor::new(&data))?;
    if let Some(last) = demuxer.header().frame_count.checked_sub(1) {
        demuxer.read(last, &mut Packets::default())?;
    }
    let mut video = Video::new(Cursor::new(data))?;
    video.set_audio_tracks(&[])?;
    Ok(video)
}

/// Draws the frame showing at `time` into `image`, unless it's there already.
fn draw(
    video: &mut Video,
    time: Duration,
    path: &str,
    image: &Handle<Image>,
    images: &mut Assets<Image>,
) {
    loop {
        match video.advance_to(time) {
            Ok(Some(frame)) => {
                if let Some(mut image) = images.get_mut(image) {
                    let picture = frame.picture();
                    let size = picture.width() as usize * picture.height() as usize * 4;
                    let data = image.data.get_or_insert_default();
                    data.resize(size, 0);
                    picture.write_rgba(data);
                }
                return;
            }
            Ok(None) => return,
            Err(e) => {
                warn!("{path}: {e}");
                // Anything else is damage to one frame, with others after it.
                if matches!(e, debink::Error::Io(_)) {
                    return;
                }
            }
        }
    }
}

/// A black picture the size of a video's frames, for them to be drawn
/// into.
fn blank(header: &debink::Header) -> Image {
    let size = Extent3d {
        width: header.width,
        height: header.height,
        depth_or_array_layers: 1,
    };
    Image::new_fill(
        size,
        TextureDimension::D2,
        &[0, 0, 0, 255],
        TextureFormat::Rgba8UnormSrgb,
        RenderAssetUsages::default(),
    )
}

/// The first audio track, if there's one, decoded whole as a WAV file of
/// 16-bit samples.
fn sound(video: &mut Video, path: &str) -> Option<Vec<u8>> {
    if video.header().audio.is_empty() {
        return None;
    }
    match video.decode_audio(0) {
        Ok(audio) => Some(wav(&audio.samples, audio.channels, audio.sample_rate)),
        Err(e) => {
            warn!("{path}: its sound: {e}");
            None
        }
    }
}

fn wav(samples: &[f32], channels: u16, rate: u32) -> Vec<u8> {
    let bytes = samples.len() as u32 * 2;
    let mut out = Vec::with_capacity(44 + bytes as usize);
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&(36 + bytes).to_le_bytes());
    out.extend_from_slice(b"WAVEfmt ");
    out.extend_from_slice(&16u32.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&channels.to_le_bytes());
    out.extend_from_slice(&rate.to_le_bytes());
    out.extend_from_slice(&(rate * channels as u32 * 2).to_le_bytes());
    out.extend_from_slice(&(channels * 2).to_le_bytes());
    out.extend_from_slice(&16u16.to_le_bytes());
    out.extend_from_slice(b"data");
    out.extend_from_slice(&bytes.to_le_bytes());
    for s in samples {
        out.extend_from_slice(&((s.clamp(-1.0, 1.0) * 32767.0) as i16).to_le_bytes());
    }
    out
}

/// While a video plays nothing else hears the mouse, but for what opens
/// over it. A campaign's video takes the keys too, and Esc stops it.
fn hold_input(
    mut playing: Query<(&mut Playing, &Hovered)>,
    mut keys: ResMut<ButtonInput<KeyCode>>,
    mut typed: ResMut<Messages<KeyboardInput>>,
    mut buttons: ResMut<ButtonInput<MouseButton>>,
    mut scrolled: ResMut<AccumulatedMouseScroll>,
) {
    if playing.is_empty() {
        return;
    }
    // A menu open over a match's video takes the mouse as usual.
    if playing
        .iter()
        .any(|(p, hovered)| !p.over_match || hovered.get())
    {
        buttons.reset_all();
        *scrolled = AccumulatedMouseScroll::default();
    }
    if playing.iter().all(|(p, _)| p.over_match) {
        return;
    }
    if keys.just_pressed(KeyCode::Escape) {
        (playing.iter_mut())
            .filter(|(p, _)| !p.over_match)
            .for_each(|(mut p, _)| p.stopped = true);
    }
    keys.reset_all();
    typed.clear();
}

fn hide_pointer(
    playing: Query<(), With<Playing>>,
    mut windows: Query<&mut CursorOptions, With<PrimaryWindow>>,
) {
    let visible = playing.is_empty();
    for mut cursor in &mut windows {
        if cursor.visible != visible {
            cursor.visible = visible;
        }
    }
}

/// Draws each video's frame for the time, and ends those played out or
/// stopped.
fn show(
    mut playing: Query<(Entity, &mut Playing)>,
    time: Res<Time<Real>>,
    mut images: ResMut<Assets<Image>>,
    mut commands: Commands,
) {
    let now = time.elapsed();
    for (e, mut p) in &mut playing {
        let p = &mut *p;
        let started = *p.started.get_or_insert(now);
        let played = now - started;
        if !p.stopped {
            draw(&mut p.video, played, &p.path, &p.image, &mut images);
        }
        if p.stopped || played >= p.video.header().duration() {
            info!(
                "{}: {}",
                p.path,
                if p.stopped { "stopped" } else { "ended" }
            );
            if let Some(sound) = p.sound {
                commands.entity(sound).try_despawn();
            }
            commands.entity(e).try_despawn();
            if let Some(then) = p.then.take() {
                commands.queue(then);
            }
        }
    }
}

/// Lets what a video paused go on, however it went: ended, stopped, or
/// gone with the match.
fn release(
    gone: On<Remove<Playing>>,
    playing: Query<&Playing>,
    sinks: Query<(&AudioSink, Option<&crate::sound::Playing>), With<Held>>,
    orders: Option<Res<Orders>>,
    volumes: Res<Volumes>,
    mut commands: Commands,
) {
    let Ok(p) = playing.get(gone.entity) else {
        return;
    };
    debug!("{}: {} sounds go on", p.path, p.held.len());
    // Speech stays still while the match is paused, and music while it's
    // turned all the way down.
    let match_paused = orders.is_some_and(|o| o.paused());
    let music_silent = volumes.of(AudioCategory::Music) <= 0.0;
    for &e in &p.held {
        if let Ok((sink, sound)) = sinks.get(e) {
            let stays = match sound.map(|s| s.category()) {
                Some(AudioCategory::Speech) => match_paused,
                Some(_) => false,
                None => music_silent,
            };
            if !stays {
                sink.play();
            }
            commands.entity(e).remove::<Held>();
        }
    }
}

/// How many of what the triggers have shown were looked at, this match.
#[derive(Resource, Default)]
struct Seen(usize);

/// Plays each video the map's triggers play, and tells them when it ends.
fn play_from_triggers(sim: Res<Sim>, mut seen: ResMut<Seen>, mut commands: Commands) {
    let shown = &sim.0.triggers.shown;
    for s in shown.get(seen.0..).unwrap_or_default() {
        if let Scripted::Cutscene(video) = &s.scripted {
            let video = video.clone();
            commands.queue(move |world: &mut World| {
                let ended = video.clone();
                play(world, &video, true, move |world| tell_ended(world, ended));
            });
        }
    }
    seen.0 = shown.len();
}

fn tell_ended(world: &mut World, video: String) {
    let Some(player) = world.resource::<Local>().0 else {
        return;
    };
    if !world.contains_resource::<Orders>() {
        return;
    }
    world.resource_scope(|world, mut orders: Mut<Orders>| {
        let sim = &world.resource::<Sim>().0;
        // Another player's machine may have said so first.
        _ = orders.give(sim, player, Command::CutsceneEnded { video });
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Two frames of plain grey, 16 by 16, in the format's last revision.
    fn bik() -> Vec<u8> {
        let header_len = 48 + 3 * 4;
        // Four bytes to skip, then a word for each plane: a bit that says it's
        // all one value, and the value.
        let frame: Vec<u8> = [0, 257, 257, 257u32]
            .iter()
            .flat_map(|v| v.to_le_bytes())
            .collect();
        let size = header_len + 2 * frame.len() as u32;
        let (first, second) = (header_len, header_len + frame.len() as u32);
        let mut out = b"BIKk".to_vec();
        let header = [size - 8, 2, 16, 0, 16, 16, 10, 1, 0, 0, 0];
        for v in header.into_iter().chain([first | 1, second, size]) {
            out.extend(v.to_le_bytes());
        }
        out.extend(frame.repeat(2));
        out
    }

    #[test]
    fn a_video_cut_short_isnt_played() {
        let whole = bik();
        let mut video = open(whole.clone()).unwrap();
        let frame = video.advance_to(Duration::from_millis(100)).unwrap();
        assert_eq!(frame.unwrap().index(), 1);
        assert!(open(whole[..whole.len() - 1].to_vec()).is_err());
    }

    #[test]
    fn sound_is_written_as_a_wav_file() {
        let wav = wav(&[0.0, 1.0, -1.0, 0.5], 2, 22050);
        assert_eq!(&wav[..4], b"RIFF");
        assert_eq!(wav.len(), 44 + 8);
        assert_eq!(
            u32::from_le_bytes(wav[28..32].try_into().unwrap()),
            22050 * 4
        );
        let samples: Vec<i16> = (wav[44..].chunks(2))
            .map(|b| i16::from_le_bytes([b[0], b[1]]))
            .collect();
        assert_eq!(samples, [0, 32767, -32767, 16383]);
    }
}
