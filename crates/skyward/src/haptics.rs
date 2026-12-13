use crate::waveform::{made, scaled, share, ticks, RATE, TICKS_RATE};
use anyhow::{anyhow, ensure, Context, Result};
use evdev::raw_stream::RawDevice;
use skyward_config::Strength;
use std::fs::{self, File, OpenOptions};
use std::io::{self, Write};
use std::os::fd::AsRawFd;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

// linux/input-event-codes.h
const EV_FF: u16 = 0x15;
const FF_PERIODIC: u16 = 0x51;
const FF_CUSTOM: u16 = 0x5d;
const FF_SINE: u16 = 0x5a;
const FF_GAIN: u16 = 0x60;

/// Other motors play ticks at this fixed share of the drive they give
/// samples at in full: the 17 Ultra's own system uses 3527 mV of 8500 mV.
const TICKS_STRENGTH: f32 = 0.415;
/// How long the ticks stay loaded once their samples have run out, as the
/// phone's own system leaves them: the motor comes to rest on its own
/// before taking them away brakes it.
const TICKS_REST: Duration = Duration::from_millis(40);

/// The vibration motor, played through the kernel's force-feedback
/// events. The driver fills its queue with a made click's samples as the
/// click is loaded, refilling it for no second play, and keeps the click
/// playing after its samples have run out, even when told to stop, until
/// the click is taken away. So each click is loaded as it is played, at the
/// strength the slider gives, and taken away once it has played out.
pub struct Haptics {
    dev: File,
    click: Click,
    ticks: Click,
    strength: Strength,
    /// Whether the driver is given the strength in the samples it plays.
    scale_samples: bool,
    /// The motor's resonant frequency in hertz, which a sine fallback is
    /// played at.
    hz: f32,
    /// The click playing, by its slot and its count, until it is taken
    /// away; a click taken away early by the next is not taken away again.
    playing: Arc<Mutex<Option<(i16, u64)>>>,
    clicks: u64,
}

/// What a click is.
enum Click {
    /// A finite waveform in the CS40L26's firmware RAM.
    CirrusRam(skyward_config::CirrusWaveform),
    /// A waveform the driver keeps, by its number, played through the
    /// CS40L26 driver's composite section array at the slider's share of
    /// its full drive, as the driver ignores the magnitude a kept waveform
    /// is given.
    Composite(i16),
    /// A waveform the driver keeps, by its number. The driver says how long
    /// it plays as it loads it.
    Kept(i16),
    /// Samples made at the motor's resonant frequency, which the driver
    /// plays as they are, at `rate` a second.
    Samples { data: Vec<i8>, rate: u32 },
}

impl Haptics {
    /// The force-feedback device and the configured click. Loading a click
    /// fills the driver's queue with what it plays, so the click is loaded
    /// only as it is played.
    pub fn open(cfg: &skyward_config::Haptics) -> Result<Haptics> {
        let (path, dev, cirrus) = motor()?;
        let cirrus_ram = match cfg.cirrus_ram.as_ref() {
            Some(profile) if cirrus => {
                let name = path.file_name().and_then(|name| name.to_str()).context("input device name")?;
                let version_path = format!("/sys/class/input/{name}/device/default/fw_rev");
                match fs::read_to_string(&version_path) {
                    Ok(version) if version.trim() == profile.firmware => {
                        eprintln!("haptics: using CS40L26 RAM profile for firmware {}", profile.firmware);
                        Some(profile)
                    }
                    Ok(version) => {
                        eprintln!(
                            "haptics: CS40L26 firmware {} does not match RAM profile {}; keeping composite playback",
                            version.trim(),
                            profile.firmware
                        );
                        None
                    }
                    Err(error) => {
                        eprintln!("haptics: cannot read {version_path}: {error}; keeping composite playback");
                        None
                    }
                }
            }
            Some(_) => {
                eprintln!("haptics: configured CS40L26 RAM profile, but the selected motor is not cs40l26_input; keeping configured playback");
                None
            }
            None => None,
        };
        // A driver that gives its motor's resonance in no file the recovery
        // can read, as the CS40L26's does behind a hex calibration register,
        // leaves the configuration to say it.
        let hz = match cfg.frequency {
            Some(hz) => hz,
            None => resonance(&cfg.resonance)?,
        };
        let click = if let Some(profile) = cirrus_ram {
            Click::CirrusRam(profile.click)
        } else {
            match cfg.click {
                Some(id) if cfg.composite => {
                    eprintln!("haptics {}: clicks with waveform {id} at the slider's strength through the driver's composite, ticks made for a motor swinging at {hz} Hz", path.display());
                    Click::Composite(id)
                }
                Some(id) => {
                    eprintln!("haptics {}: clicks with waveform {id}, ticks made for a motor swinging at {hz} Hz", path.display());
                    Click::Kept(id)
                }
                None => {
                    eprintln!("haptics {}: clicks and ticks made for a motor swinging at {hz} Hz", path.display());
                    Click::Samples { data: made(hz), rate: RATE }
                }
            }
        };
        let ticks = cirrus_ram.map_or_else(
            || Click::Samples { data: ticks(hz), rate: TICKS_RATE },
            |profile| Click::CirrusRam(profile.screen_off),
        );
        Ok(Haptics { dev, click, ticks, strength: cfg.strength, scale_samples: cfg.scale_samples, hz, playing: Arc::new(Mutex::new(None)), clicks: 0 })
    }

    /// One short click at the strength the slider's `position` gives, after
    /// taking away one still playing. Gives how long it plays.
    pub fn click(&mut self, position: f32) -> Result<Duration> {
        self.start(false, share(&self.strength, position))
    }

    /// The ticks of the screen going off, as strong as the phone's own
    /// system plays them whatever the slider says. Gives how long they play.
    pub fn ticks(&mut self, position: f32) -> Result<Duration> {
        let strength = if matches!(&self.ticks, Click::CirrusRam(_)) { share(&self.strength, position) } else { TICKS_STRENGTH };
        self.start(true, strength)
    }

    /// Play the ticks, or else the click, at `share` of its full strength,
    /// after taking away what still plays.
    fn start(&mut self, ticks: bool, share: f32) -> Result<Duration> {
        let mut playing = self.playing.lock().expect("no thread panics while it holds the click playing");
        if let Some((slot, _)) = playing.take() {
            erase(&self.dev, slot).context("take away the click still playing")?;
        }
        let effect = if ticks { &self.ticks } else { &self.click };
        if matches!(effect, Click::CirrusRam(_)) {
            let gain = (share.clamp(0.0, 1.0) * 100.0).round() as i32;
            event(&mut self.dev, FF_GAIN, gain).context("set CS40L26 strength")?;
        }
        let loaded = upload(&self.dev, effect, share, self.scale_samples, self.hz).context("load the click")?;
        play(&mut self.dev, loaded.slot).context("play the click")?;
        self.clicks += 1;
        let this = (loaded.slot, self.clicks);
        *playing = Some(this);
        drop(playing);
        let dev = self.dev.try_clone().context("share the motor")?;
        let settle = if matches!(effect, Click::CirrusRam(_)) { Duration::from_millis(40) } else { Duration::ZERO };
        let length = loaded.length
            + settle
            + if ticks && !matches!(effect, Click::CirrusRam(_)) { TICKS_REST } else { Duration::ZERO };
        let length = if matches!(effect, Click::CirrusRam(_)) { length.max(Duration::from_millis(100)) } else { length };
        // Timed from now: a thread may wait a while before it first runs.
        let until = Instant::now() + length;
        let playing = self.playing.clone();
        std::thread::spawn(move || {
            std::thread::sleep(until.saturating_duration_since(Instant::now()));
            let mut playing = playing.lock().expect("no thread panics while it holds the click playing");
            if *playing == Some(this) {
                *playing = None;
                if let Err(e) = erase(&dev, this.0) {
                    eprintln!("take away the click: {e}");
                }
            }
        });
        Ok(length)
    }
}

/// Play the configured click once at the slider's `position`, or else the
/// ticks of the screen going off, saying how strongly and for how long, for
/// trying out a motor.
pub fn probe(cfg: &skyward_config::Haptics, position: f32, ticks: bool) -> Result<()> {
    let mut haptics = Haptics::open(cfg)?;
    let (what, strength, length) = if ticks {
        let strength = if matches!(&haptics.ticks, Click::CirrusRam(_)) { share(&cfg.strength, position) } else { TICKS_STRENGTH };
        ("ticks", strength, haptics.ticks(position)?)
    } else {
        ("click", share(&cfg.strength, position), haptics.click(position)?)
    };
    // Once it has played out, what played goes with the device as the
    // command ends.
    std::thread::sleep(length);
    println!("played the {what} at {strength:.3} of the full strength, {} ms long", length.as_millis());
    Ok(())
}

/// The first input device under /dev/input that takes periodic
/// force-feedback effects, opened for writing.
fn motor() -> Result<(PathBuf, File, bool)> {
    for (path, dev) in evdev::raw_stream::enumerate() {
        if takes_periodic(&dev) {
            let file = OpenOptions::new().read(true).write(true).open(&path).with_context(|| format!("open {}", path.display()))?;
            let cirrus = dev.name() == Some("cs40l26_input");
            return Ok((path, file, cirrus));
        }
    }
    Err(anyhow!("no input device takes force-feedback effects"))
}

fn takes_periodic(dev: &RawDevice) -> bool {
    dev.supported_ff().is_some_and(|ff| ff.contains(evdev::FFEffectCode::FF_PERIODIC))
}

/// The motor's resonant frequency in hertz, from the file the driver says
/// it in, in tenths of a hertz.
fn resonance(file: &str) -> Result<f32> {
    let text = fs::read_to_string(file).with_context(|| format!("read {file}"))?;
    let tenths: u32 = text.split_whitespace().next().and_then(|n| n.parse().ok()).with_context(|| format!("{file} holds {text:?}"))?;
    ensure!(tenths > 0, "{file} says the motor swings at 0 Hz");
    Ok(tenths as f32 / 10.0)
}

/// A click as the driver loaded it: the slot the kernel keeps it in, and
/// how long it plays.
struct Loaded {
    slot: i16,
    length: Duration,
}

/// Samples handed to the driver to play as they are, as its
/// `custom_fifo_data` lays them out.
#[repr(C)]
struct Samples {
    /// Unused by the driver.
    index: u32,
    length: u32,
    rate: u32,
    data: *const i8,
}

/// How long a composite click is left playing before it is taken away, as
/// long as the waveform the driver keeps that it names.
const COMPOSITE_CLICK: Duration = Duration::from_millis(60);

/// The CS40L26 driver's composite (`WT_TYPE_V6_COMPOSITE`) custom data: a
/// header and then a section for each kept waveform, the sections packed
/// three bytes to a DSP word with a zero byte leading each and big-endian
/// within the word. A section names the kept waveform by `index` and plays
/// it at `amplitude` of its full drive, once, then the 16-bit delay to the
/// next effect.
fn composite(sections: &[(u8, u8)]) -> Vec<u8> {
    let mut bytes = Vec::with_capacity(4 + sections.len() * 8);
    // The header: padding, the sections' count, and the whole repeated.
    bytes.extend_from_slice(&[0x00, 0x00, sections.len() as u8, 0x00]);
    for &(amplitude, index) in sections {
        // The section's amplitude, index, repeat and flags.
        bytes.extend_from_slice(&[0x00, amplitude, index, 0x00]);
        // The section's flags and its 16-bit delay to the next effect.
        bytes.extend_from_slice(&[0x00, 0x00, 0x00, 0x00]);
    }
    bytes
}

/// Load `click` at `share` of its full strength as a custom periodic
/// effect in a slot of its own. The driver drives the motor at the click's
/// highest voltage times the magnitude; where it is given the strength in
/// the samples it plays, `scale_samples`, they are made that share of
/// themselves and the magnitude is the full one.
fn upload(dev: &File, click: &Click, share: f32, scale_samples: bool, hz: f32) -> Result<Loaded> {
    let share = share.clamp(0.0, 1.0);
    // Kept until the driver has copied what the effect points to.
    let lighter = match click {
        Click::Samples { data, .. } if scale_samples => Some(scaled(data, share)),
        _ => None,
    };
    // The CS40L26 driver's composite section array, the click's waveform
    // played at the slider's share of its full drive; the driver reads the
    // strength here, not from the magnitude.
    let mut composite = match click {
        Click::Composite(id) => Some(composite(&[((share * 100.0).round().clamp(0.0, 100.0) as u8, *id as u8)])),
        _ => None,
    };
    // The driver tells the two kinds apart by the length in bytes of what
    // the effect points to, and loads nothing for any other length, though
    // the upload still succeeds. For a waveform it keeps it reads the
    // waveform's number from the first of three values and writes how long
    // it plays into the other two, in whole seconds and then milliseconds.
    let mut kept: [i16; 3] = [0; 3];
    let mut cirrus_ram: [i16; 2] = [0; 2];
    let mut samples = Samples { index: 0, length: 0, rate: RATE, data: std::ptr::null() };
    // The length the driver is given, in bytes where it reads them as they
    // are and in 16-bit words where it copies twice as many.
    let (len, data) = match click {
        Click::Composite(_) => {
            let bytes = composite.as_mut().expect("a composite click is given its section array");
            (bytes.len() as u32 / 2, bytes.as_mut_ptr().cast::<i16>())
        }
        Click::Kept(id) => {
            kept[0] = *id;
            (std::mem::size_of_val(&kept) as u32, kept.as_mut_ptr())
        }
        Click::CirrusRam(waveform) => {
            cirrus_ram[1] = i16::try_from(waveform.index)?;
            (cirrus_ram.len() as u32, cirrus_ram.as_mut_ptr())
        }
        Click::Samples { data, rate } => {
            samples.length = u32::try_from(data.len())?;
            samples.rate = *rate;
            samples.data = lighter.as_deref().unwrap_or(data).as_ptr();
            (std::mem::size_of::<Samples>() as u32, (&mut samples as *mut Samples).cast::<i16>())
        }
    };
    let periodic = libc::ff_periodic_effect {
        waveform: FF_CUSTOM,
        period: 0,
        magnitude: if matches!(click, Click::CirrusRam(_)) {
            0
        } else if lighter.is_some() {
            i16::MAX
        } else {
            (share * f32::from(i16::MAX)).round() as i16
        },
        offset: 0,
        phase: 0,
        envelope: libc::ff_envelope { attack_length: 0, attack_level: 0, fade_length: 0, fade_level: 0 },
        custom_len: len as u32,
        custom_data: data,
    };
    let mut effect = libc::ff_effect {
        type_: FF_PERIODIC,
        id: -1,
        direction: 0,
        trigger: libc::ff_trigger { button: 0, interval: 0 },
        replay: libc::ff_replay { length: 0, delay: 0 },
        u: [0; 4],
    };
    // The union holds the periodic effect; it is exactly as large.
    const _: () = assert!(std::mem::size_of::<libc::ff_periodic_effect>() == std::mem::size_of::<[u64; 4]>());
    effect.u = unsafe { std::mem::transmute::<libc::ff_periodic_effect, [u64; 4]>(periodic) };
    // EVIOCSFF: _IOW('E', 0x80, struct ff_effect)
    let size = std::mem::size_of::<libc::ff_effect>() as u32;
    let request = (1u32 << 30) | (size << 16) | (u32::from(b'E') << 8) | 0x80;
    if unsafe { libc::ioctl(dev.as_raw_fd(), request as _, &mut effect) } < 0 {
        let refused = io::Error::last_os_error();
        // A driver may take custom periodic data only in a format of its own,
        // as the CS40L26 does, and refuse the samples a click is made of; it
        // plays a sine at the motor's own frequency instead.
        let sine = libc::ff_periodic_effect {
            waveform: FF_SINE,
            period: (1_000_000.0 / hz).round().clamp(1.0, f32::from(u16::MAX)) as u16,
            magnitude: (share.clamp(0.0, 1.0) * f32::from(i16::MAX)).round() as i16,
            offset: 0,
            phase: 0,
            envelope: libc::ff_envelope { attack_length: 0, attack_level: 0, fade_length: 0, fade_level: 0 },
            custom_len: 0,
            custom_data: std::ptr::null_mut(),
        };
        effect.id = -1;
        effect.u = unsafe { std::mem::transmute::<libc::ff_periodic_effect, [u64; 4]>(sine) };
        if unsafe { libc::ioctl(dev.as_raw_fd(), request as _, &mut effect) } < 0 {
            return Err(refused.into());
        }
        return Ok(Loaded { slot: effect.id, length: Duration::from_millis(20) });
    }
    let length = match click {
        Click::Composite(_) => COMPOSITE_CLICK,
        Click::Kept(id) => {
            let [_, seconds, millis] = kept;
            let length = Duration::from_secs(u64::try_from(seconds)?) + Duration::from_millis(u64::try_from(millis)?);
            ensure!(!length.is_zero(), "the driver loaded waveform {id} without saying how long it plays");
            length
        }
        Click::CirrusRam(waveform) => Duration::from_millis(u64::from(waveform.samples.div_ceil(8) + 20)),
        // The queue is full before the samples start playing.
        Click::Samples { data, rate } => Duration::from_secs_f64(data.len() as f64 / f64::from(*rate)),
    };
    Ok(Loaded { slot: effect.id, length })
}

/// Start the loaded effect in slot `id`.
fn play(dev: &mut File, id: i16) -> io::Result<()> {
    event(dev, id as u16, 1)
}

fn event(dev: &mut File, code: u16, value: i32) -> io::Result<()> {
    let event = libc::input_event { time: libc::timeval { tv_sec: 0, tv_usec: 0 }, type_: EV_FF, code, value };
    let bytes = unsafe { std::slice::from_raw_parts((&event as *const libc::input_event).cast::<u8>(), std::mem::size_of::<libc::input_event>()) };
    dev.write_all(bytes)
}

/// Take the effect in slot `id` away, which stops it for good.
fn erase(dev: &File, id: i16) -> io::Result<()> {
    // EVIOCRMFF: _IOW('E', 0x81, int)
    let request = (1u32 << 30) | ((std::mem::size_of::<libc::c_int>() as u32) << 16) | (u32::from(b'E') << 8) | 0x81;
    if unsafe { libc::ioctl(dev.as_raw_fd(), request as _, libc::c_int::from(id)) } < 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}
