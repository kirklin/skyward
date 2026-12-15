//! The CPUs, run as the phone's own system runs them once it has started.
//! A recovery's init leaves them as the kernel starts them: every core at
//! its top frequency, and on Qualcomm phones none powered down while idle.

use anyhow::{Context, Result};
use std::fs;
use std::path::{Path, PathBuf};

/// Where the kernel keeps the CPUs' frequency policies, one per cluster.
const CPUFREQ: &str = "/sys/devices/system/cpu/cpufreq";

/// The governors that set a cluster's frequency by its load, the one to
/// take first: Qualcomm's, which the phones' own boot scripts set, then the
/// kernel's own.
const GOVERNORS: [&str; 2] = ["walt", "schedutil"];

/// Qualcomm's CPU idle driver keeps idle cores from powering down until it
/// is told to let them, as the phones' own boot scripts tell it: the GKI
/// kernels' qcom_lpm, and the older kernels' lpm_levels (the S20 FE's
/// 4.19, whose boot command line starts it with sleep disabled).
const SLEEP_SWITCHES: [&str; 2] =
    ["/sys/devices/system/cpu/qcom_lpm/parameters/sleep_disabled", "/sys/module/lpm_levels/parameters/sleep_disabled"];

/// The idle switch this phone's kernel has, the GKI one where both show.
fn sleep_switch() -> &'static Path {
    SLEEP_SWITCHES.iter().map(Path::new).find(|p| p.exists()).unwrap_or(Path::new(SLEEP_SWITCHES[0]))
}

/// Where the kernel keeps the devices whose clocks follow their load: the
/// buses between the CPUs, their caches and memory, and the storage.
const DEVFREQ: &str = "/sys/class/devfreq";

/// The kernel's interrupts, by number and name, and where each is steered.
const INTERRUPTS: &str = "/proc/interrupts";
const IRQ: &str = "/proc/irq";

/// The words in a devfreq device's name that make it one an install waits
/// on: the buses to memory and the caches (Qualcomm's `cpu-cpu-llcc-bw`,
/// `cpu-llcc-ddr-bw`, `cpu0-cpu-l3-lat` and the like) and the UFS storage.
/// The GPU's are left alone.
const BUSES: [&str; 9] = ["bw", "cpubw", "llcc", "ddr", "l3", "lat", "memlat", "bimc", "ufshc"];

/// The words of devfreq devices that are other processors' buses, which
/// an install does not use: the NPU's, the compute DSP's, the GPU's. The
/// S20 FE lists `npu-npu-ddr-latfloor` and `cdsp-cdsp-l3-lat` among the
/// CPUs' own.
const OTHERS: [&str; 6] = ["npu", "npudsp", "cdsp", "kgsl", "gpubw", "gpu"];

/// Whether devfreq device `name` is a bus to memory or the storage.
fn is_bus(name: &str) -> bool {
    let name = name.to_ascii_lowercase();
    let words: Vec<&str> = name.split(|c: char| !c.is_ascii_alphanumeric()).collect();
    !words.iter().any(|w| OTHERS.contains(w)) && words.iter().any(|w| BUSES.contains(w))
}

/// Whether interrupt `name` is the USB controller's, where what the
/// computer sends comes in: Synopsys' DWC3, on Qualcomm `a600000.dwc3`.
fn is_usb(name: &str) -> bool {
    name == "dwc3" || name.ends_with(".dwc3")
}

/// Where a boost finds what it sets: on a phone, the kernel's own files.
struct Places<'a> {
    cpufreq: &'a Path,
    sleep: &'a Path,
    devfreq: &'a Path,
    interrupts: &'a Path,
    irq: &'a Path,
}

/// Have each cluster's frequency follow its load, and let idle cores power
/// down where Qualcomm's idle driver keeps them up: what was done, for the
/// log.
pub fn run_as_system() -> Result<Vec<String>> {
    let policies = policies(Path::new(CPUFREQ))?;
    let mut done = Vec::new();
    for policy in &policies {
        let name = policy.file_name().expect("a policy has a name").to_string_lossy().into_owned();
        let available = fs::read_to_string(policy.join("scaling_available_governors")).with_context(|| format!("read {name}'s governors"))?;
        match governor(&available) {
            Some(g) => {
                fs::write(policy.join("scaling_governor"), g).with_context(|| format!("set {name}'s governor to {g}"))?;
                done.push(format!("{name} {g}"));
            }
            None => done.push(format!("{name} offers none of {GOVERNORS:?}, only {}", available.trim())),
        }
    }
    let sleep = sleep_switch();
    if sleep.exists() {
        fs::write(sleep, "N").with_context(|| format!("write {}", sleep.display()))?;
        done.push("idle cores power down".into());
    }
    Ok(done)
}

/// The governor to run a cluster with, of the ones `available` lists.
fn governor(available: &str) -> Option<&'static str> {
    GOVERNORS.into_iter().find(|g| available.split_whitespace().any(|a| a == *g))
}

/// The CPUs at full speed for heavy work, such as an install that waits on
/// the cable and the storage in turns: every cluster on the `performance`
/// governor, and no idle core powered down, as the recovery's init leaves
/// them. What each was before comes back when this is dropped, whatever
/// ends the work.
#[derive(Debug)]
pub struct Boost {
    /// Each cluster's governor file and the governor it had.
    governors: Vec<(PathBuf, String)>,
    /// Each bus's and the storage's governor file, and what it had.
    buses: Vec<(PathBuf, String)>,
    /// Each interrupt steered to the fast cores, and where it was.
    irqs: Vec<(PathBuf, String)>,
    /// Qualcomm's idle switch and what it said, where the phone has one.
    sleep: Option<(PathBuf, String)>,
    /// What was done, for the log.
    pub done: Vec<String>,
}

impl Boost {
    /// Boost the CPUs this phone has.
    pub fn start() -> Boost {
        Boost::start_in(&Places {
            cpufreq: Path::new(CPUFREQ),
            sleep: sleep_switch(),
            devfreq: Path::new(DEVFREQ),
            interrupts: Path::new(INTERRUPTS),
            irq: Path::new(IRQ),
        })
    }

    /// Boost the clusters, the idle switch, the buses to memory and the
    /// storage, and steer the USB controller's interrupt to the fast cores.
    /// What cannot be set is left as it is and logged; the work goes on at
    /// whatever speed it gets. A phone without devfreq or the interrupt
    /// says nothing of them.
    fn start_in(at: &Places) -> Boost {
        Boost::start_without(at, &crate::off::switched_off)
    }

    /// [`start_in`], leaving alone what `off` names: `buses`, `ufs`,
    /// `usb-irq`.
    ///
    /// [`start_in`]: Boost::start_in
    fn start_without(at: &Places, off: &dyn Fn(&str) -> bool) -> Boost {
        let (cpufreq, sleep) = (at.cpufreq, at.sleep);
        let mut boost = Boost { governors: Vec::new(), buses: Vec::new(), irqs: Vec::new(), sleep: None, done: Vec::new() };
        let policies = match policies(cpufreq) {
            Ok(p) => p,
            Err(e) => {
                boost.done.push(format!("{e:#}"));
                Vec::new()
            }
        };
        for policy in policies {
            let name = policy.file_name().expect("a policy has a name").to_string_lossy().into_owned();
            let file = policy.join("scaling_governor");
            let was = match fs::read_to_string(&file) {
                Ok(was) => was.trim().to_string(),
                Err(e) => {
                    boost.done.push(format!("{name}: read its governor: {e}"));
                    continue;
                }
            };
            if was == "performance" {
                continue;
            }
            match fs::write(&file, "performance") {
                Ok(()) => {
                    boost.done.push(format!("{name} {was} -> performance"));
                    boost.governors.push((file, was));
                }
                Err(e) => boost.done.push(format!("{name}: set performance: {e}")),
            }
        }
        if let Ok(was) = fs::read_to_string(sleep) {
            let was = was.trim().to_string();
            if was != "Y" {
                match fs::write(sleep, "Y") {
                    Ok(()) => {
                        boost.done.push("idle cores kept up".into());
                        boost.sleep = Some((sleep.to_path_buf(), was));
                    }
                    Err(e) => boost.done.push(format!("keep idle cores up: {e}")),
                }
            }
        }
        boost.boost_buses(at.devfreq, !off("buses"), !off("ufs"));
        if off("usb-irq") {
            boost.done.push("usb-irq switched off".into());
        } else {
            boost.steer_usb(at.interrupts, at.irq, &fast_cpus_in(cpufreq));
        }
        if off("buses") {
            boost.done.push("buses switched off".into());
        }
        if off("ufs") {
            boost.done.push("ufs switched off".into());
        }
        boost
    }

    /// Run every bus to memory and the storage under `devfreq` flat out,
    /// where its device offers the `performance` governor.
    fn boost_buses(&mut self, devfreq: &Path, buses: bool, ufs: bool) {
        let Ok(entries) = fs::read_dir(devfreq) else { return };
        let mut names: Vec<String> = entries.filter_map(|e| e.ok()?.file_name().into_string().ok()).filter(|n| is_bus(n)).collect();
        names.sort();
        for name in names {
            let dir = devfreq.join(&name);
            // UFS is run flat out by its own driver, which stops scaling its
            // clocks and sets them to the top where told to; its devfreq
            // governor cannot be changed while the controller sleeps
            // (drivers/scsi/ufs/ufshcd.c, clkscale_enable).
            let scaling = dir.join("device").join("clkscale_enable");
            if scaling.exists() && !ufs {
                continue;
            }
            if let Ok(was) = fs::read_to_string(&scaling).map(|w| w.trim().to_string()) {
                if was != "0" {
                    match fs::write(&scaling, "0") {
                        Ok(()) => {
                            self.done.push(format!("{name} clocks scaled {was} -> 0, at the top"));
                            self.buses.push((scaling, was));
                        }
                        Err(e) => self.done.push(format!("{name}: stop scaling its clocks: {e}")),
                    }
                }
                continue;
            }
            if !buses {
                continue;
            }
            let offers = fs::read_to_string(dir.join("available_governors")).is_ok_and(|a| a.split_whitespace().any(|g| g == "performance"));
            if !offers {
                continue;
            }
            let file = dir.join("governor");
            let Ok(was) = fs::read_to_string(&file).map(|w| w.trim().to_string()) else { continue };
            if was == "performance" {
                continue;
            }
            match fs::write(&file, "performance") {
                Ok(()) => {
                    self.done.push(format!("{name} {was} -> performance"));
                    self.buses.push((file, was));
                }
                Err(e) => self.done.push(format!("{name}: set performance: {e}")),
            }
        }
    }

    /// Steer the USB controller's interrupts, as `interrupts` lists them,
    /// to `cpus`: what the computer sends is then taken in on a fast core,
    /// not the slow one the kernel starts them on.
    fn steer_usb(&mut self, interrupts: &Path, irq: &Path, cpus: &[usize]) {
        if cpus.is_empty() {
            return;
        }
        let Ok(list) = fs::read_to_string(interrupts) else { return };
        let to = cpus.iter().map(usize::to_string).collect::<Vec<_>>().join(",");
        for line in list.lines() {
            let mut words = line.split_whitespace();
            let Some(number) = words.next().and_then(|n| n.strip_suffix(':')).and_then(|n| n.parse::<u32>().ok()) else { continue };
            let Some(name) = words.last().filter(|n| is_usb(n)) else { continue };
            let file = irq.join(number.to_string()).join("smp_affinity_list");
            let Ok(was) = fs::read_to_string(&file).map(|w| w.trim().to_string()) else { continue };
            if was == to {
                continue;
            }
            match fs::write(&file, &to) {
                Ok(()) => {
                    self.done.push(format!("interrupt {number} ({name}) on CPUs {was} -> {to}"));
                    self.irqs.push((file, was));
                }
                Err(e) => self.done.push(format!("interrupt {number} ({name}): steer to CPUs {to}: {e}")),
            }
        }
    }
}

impl Drop for Boost {
    fn drop(&mut self) {
        // Put back in the opposite order: the interrupts, the buses, idle,
        // then the clusters.
        for (file, was) in self.irqs.drain(..).rev().chain(self.buses.drain(..).rev()) {
            let _ = fs::write(file, was);
        }
        if let Some((file, was)) = self.sleep.take() {
            let _ = fs::write(file, was);
        }
        for (file, was) in self.governors.drain(..).rev() {
            let _ = fs::write(file, was);
        }
    }
}

/// The frequency policies under `cpufreq`, one per cluster, in order.
fn policies(cpufreq: &Path) -> Result<Vec<PathBuf>> {
    let mut policies: Vec<_> = fs::read_dir(cpufreq)
        .with_context(|| format!("list {}", cpufreq.display()))?
        .map(|e| e.map(|e| e.path()))
        .collect::<std::io::Result<_>>()
        .with_context(|| format!("list {}", cpufreq.display()))?;
    policies.retain(|p| p.file_name().is_some_and(|n| n.to_string_lossy().starts_with("policy")));
    policies.sort();
    Ok(policies)
}

/// The CPUs of every cluster but the slowest: where work that runs on one
/// core at a time is done soonest. Empty where there is only one cluster,
/// where they all run as fast, or where it cannot be told.
pub fn fast_cpus() -> Vec<usize> {
    fast_cpus_in(Path::new(CPUFREQ))
}

fn fast_cpus_in(cpufreq: &Path) -> Vec<usize> {
    let read = |p: &Path, file: &str| fs::read_to_string(p.join(file)).ok();
    let clusters: Option<Vec<(u64, Vec<usize>)>> = policies(cpufreq)
        .unwrap_or_default()
        .iter()
        .map(|p| {
            let top = read(p, "cpuinfo_max_freq")?.trim().parse().ok()?;
            let cpus = read(p, "related_cpus")?.split_whitespace().map(str::parse).collect::<Result<_, _>>().ok()?;
            Some((top, cpus))
        })
        .collect();
    let Some(clusters) = clusters else { return Vec::new() };
    let Some(slowest) = clusters.iter().map(|&(top, _)| top).min() else { return Vec::new() };
    let mut fast: Vec<usize> = clusters.into_iter().filter(|&(top, _)| top > slowest).flat_map(|(_, cpus)| cpus).collect();
    fast.sort_unstable();
    fast
}

/// Each cluster's frequency now, in kHz, by its policy's name; a cluster
/// whose frequency cannot be read is left out.
pub fn frequencies() -> Vec<(String, u64)> {
    frequencies_in(Path::new(CPUFREQ))
}

fn frequencies_in(cpufreq: &Path) -> Vec<(String, u64)> {
    policies(cpufreq)
        .unwrap_or_default()
        .into_iter()
        .filter_map(|p| {
            let khz = fs::read_to_string(p.join("scaling_cur_freq")).ok()?.trim().parse().ok()?;
            Some((p.file_name()?.to_string_lossy().into_owned(), khz))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A cpufreq folder with `clusters`, each named and on a governor, and
    /// an idle switch saying `sleep`.
    fn phone(name: &str, clusters: &[(&str, &str)], sleep: &str) -> (PathBuf, PathBuf) {
        let root = std::env::temp_dir().join(format!("skyward-cpu-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        let cpufreq = root.join("cpufreq");
        for (policy, governor) in clusters {
            fs::create_dir_all(cpufreq.join(policy)).unwrap();
            fs::write(cpufreq.join(policy).join("scaling_governor"), format!("{governor}\n")).unwrap();
            fs::write(cpufreq.join(policy).join("scaling_cur_freq"), "1804800\n").unwrap();
        }
        fs::create_dir_all(cpufreq.join("ondemand")).unwrap();
        let sleep_file = root.join("sleep_disabled");
        fs::write(&sleep_file, format!("{sleep}\n")).unwrap();
        (cpufreq, sleep_file)
    }

    fn read(path: &Path) -> String {
        fs::read_to_string(path).unwrap().trim().to_string()
    }

    #[test]
    fn the_fast_cpus_are_those_of_every_cluster_but_the_slowest() {
        let (cpufreq, _) = phone("fast", &[("policy0", "walt"), ("policy4", "walt"), ("policy7", "walt")], "N");
        for (policy, top, cpus) in [("policy0", "1804800", "0 1 2 3"), ("policy4", "2419200", "4 5 6"), ("policy7", "2841600", "7")] {
            fs::write(cpufreq.join(policy).join("cpuinfo_max_freq"), format!("{top}\n")).unwrap();
            fs::write(cpufreq.join(policy).join("related_cpus"), format!("{cpus}\n")).unwrap();
        }
        assert_eq!(fast_cpus_in(&cpufreq), vec![4, 5, 6, 7]);
        fs::write(cpufreq.join("policy4").join("cpuinfo_max_freq"), "1804800\n").unwrap();
        fs::write(cpufreq.join("policy7").join("cpuinfo_max_freq"), "1804800\n").unwrap();
        assert!(fast_cpus_in(&cpufreq).is_empty(), "all as fast: none to pick");
        fs::remove_file(cpufreq.join("policy7").join("related_cpus")).unwrap();
        assert!(fast_cpus_in(&cpufreq).is_empty(), "what cannot be read picks none");
        assert!(fast_cpus_in(&cpufreq.join("missing")).is_empty());
    }

    #[test]
    fn a_boost_runs_every_cluster_flat_out_and_puts_each_back_as_it_was() {
        let (cpufreq, sleep) = phone("boost", &[("policy0", "walt"), ("policy4", "schedutil"), ("policy7", "performance")], "N");
        let none = cpufreq.join("none");
        let boost = Boost::start_without(&Places { cpufreq: &cpufreq, sleep: &sleep, devfreq: &none, interrupts: &none, irq: &none }, &|_| false);
        for policy in ["policy0", "policy4", "policy7"] {
            assert_eq!(read(&cpufreq.join(policy).join("scaling_governor")), "performance", "{policy}");
        }
        assert_eq!(read(&sleep), "Y");
        assert_eq!(boost.done, vec!["policy0 walt -> performance", "policy4 schedutil -> performance", "idle cores kept up"]);
        drop(boost);
        assert_eq!(read(&cpufreq.join("policy0/scaling_governor")), "walt");
        assert_eq!(read(&cpufreq.join("policy4/scaling_governor")), "schedutil");
        assert_eq!(read(&cpufreq.join("policy7/scaling_governor")), "performance", "one already flat out is left so");
        assert_eq!(read(&sleep), "N");
        fs::remove_dir_all(cpufreq.parent().unwrap()).unwrap();
    }

    #[test]
    fn a_phone_without_the_files_boosts_nothing_and_says_why() {
        let root = std::env::temp_dir().join(format!("skyward-cpu-none-{}", std::process::id()));
        let none = root.join("none");
        let boost = Boost::start_without(&Places { cpufreq: &root.join("cpufreq"), sleep: &root.join("sleep_disabled"), devfreq: &none, interrupts: &none, irq: &none }, &|_| false);
        assert!(boost.governors.is_empty() && boost.sleep.is_none());
        assert_eq!(boost.done.len(), 1);
        assert!(boost.done[0].starts_with("list "), "{:?}", boost.done);
    }

    #[test]
    fn a_boost_runs_the_buses_and_storage_flat_out_and_steers_usb_to_the_fast_cores_and_puts_them_back() {
        let (cpufreq, sleep) = phone("buses", &[("policy0", "walt"), ("policy4", "walt"), ("policy7", "walt")], "Y");
        for (policy, top, cpus) in [("policy0", "1804800", "0 1 2 3"), ("policy4", "2419200", "4 5 6"), ("policy7", "2841600", "7")] {
            fs::write(cpufreq.join(policy).join("cpuinfo_max_freq"), format!("{top}\n")).unwrap();
            fs::write(cpufreq.join(policy).join("related_cpus"), format!("{cpus}\n")).unwrap();
        }
        let root = cpufreq.parent().unwrap();
        let devfreq = root.join("devfreq");
        for (name, governor, offers) in [
            ("soc:qcom,cpu-cpu-llcc-bw", "bw_hwmon", "bw_hwmon performance powersave"),
            ("soc:qcom,cpu-llcc-ddr-bw", "bw_hwmon", "bw_hwmon performance"),
            ("soc:qcom,cpu0-cpu-l3-lat", "mem_latency", "mem_latency performance"),
            ("1d84000.ufshc", "simple_ondemand", "simple_ondemand performance"),
            ("3d00000.qcom,kgsl-3d0", "msm-adreno-tz", "msm-adreno-tz performance"),
            ("soc:qcom,gpubw", "bw_vbif", "bw_vbif performance"),
            ("soc:qcom,npu-npu-ddr-bw", "bw_hwmon", "bw_hwmon"),
        ] {
            fs::create_dir_all(devfreq.join(name)).unwrap();
            fs::write(devfreq.join(name).join("governor"), format!("{governor}\n")).unwrap();
            fs::write(devfreq.join(name).join("available_governors"), format!("{offers}\n")).unwrap();
        }
        // The S20 FE's UFS: its clocks scale, stopped by its own driver.
        fs::create_dir_all(devfreq.join("1d84000.ufshc/device")).unwrap();
        fs::write(devfreq.join("1d84000.ufshc/device/clkscale_enable"), "1\n").unwrap();
        let interrupts = root.join("interrupts");
        fs::write(&interrupts, "           CPU0       CPU1\n 32:   1   0   GICv3  32 Level     arch_timer\n215:   9000   0   GICv3 165 Level     a600000.dwc3\n216:   1   0   GICv3 162 Level     dwc3_msm_hs_phy\nIPI0:  5  5  Rescheduling interrupts\n").unwrap();
        let irq = root.join("irq");
        for n in ["32", "215", "216"] {
            fs::create_dir_all(irq.join(n)).unwrap();
            fs::write(irq.join(n).join("smp_affinity_list"), "0-7\n").unwrap();
        }
        let places = Places { cpufreq: &cpufreq, sleep: &sleep, devfreq: &devfreq, interrupts: &interrupts, irq: &irq };
        // Switched off for a measurement, each is left as it is.
        let off = Boost::start_without(&places, &|what| ["ufs", "buses", "usb-irq"].contains(&what));
        assert_eq!(read(&devfreq.join("1d84000.ufshc/device/clkscale_enable")), "1");
        assert_eq!(read(&devfreq.join("soc:qcom,cpu-cpu-llcc-bw/governor")), "bw_hwmon");
        assert_eq!(read(&irq.join("215/smp_affinity_list")), "0-7");
        assert!(off.done.contains(&"ufs switched off".to_string()), "{:?}", off.done);
        drop(off);
        let boost = Boost::start_without(&places, &|_| false);
        let governor = |name: &str| read(&devfreq.join(name).join("governor"));
        for name in ["soc:qcom,cpu-cpu-llcc-bw", "soc:qcom,cpu-llcc-ddr-bw", "soc:qcom,cpu0-cpu-l3-lat"] {
            assert_eq!(governor(name), "performance", "{name}");
        }
        let scaling = devfreq.join("1d84000.ufshc/device/clkscale_enable");
        assert_eq!(read(&scaling), "0", "UFS stops scaling its clocks");
        assert_eq!(governor("1d84000.ufshc"), "simple_ondemand", "through its driver, not its governor");
        assert_eq!(governor("3d00000.qcom,kgsl-3d0"), "msm-adreno-tz", "the GPU is left alone");
        assert_eq!(governor("soc:qcom,gpubw"), "bw_vbif", "and its bus");
        assert_eq!(governor("soc:qcom,npu-npu-ddr-bw"), "bw_hwmon", "one without performance is left as it is");
        assert_eq!(read(&irq.join("215/smp_affinity_list")), "4,5,6,7");
        assert_eq!(read(&irq.join("216/smp_affinity_list")), "0-7", "only the controller's own");
        assert_eq!(read(&irq.join("32/smp_affinity_list")), "0-7");
        assert!(boost.done.contains(&"interrupt 215 (a600000.dwc3) on CPUs 0-7 -> 4,5,6,7".to_string()), "{:?}", boost.done);
        drop(boost);
        assert_eq!(governor("soc:qcom,cpu-cpu-llcc-bw"), "bw_hwmon");
        assert_eq!(governor("1d84000.ufshc"), "simple_ondemand");
        assert_eq!(read(&scaling), "1", "and scales them again after");
        assert_eq!(read(&irq.join("215/smp_affinity_list")), "0-7");
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn buses_and_the_usb_interrupt_are_told_by_their_names() {
        for bus in ["soc:qcom,cpu-cpu-llcc-bw", "soc:qcom,cpu-llcc-ddr-bw", "soc:qcom,cpu4-cpu-l3-lat", "1d84000.ufshc", "soc:qcom,memlat-cpu0", "soc:qcom,cpubw"] {
            assert!(is_bus(bus), "{bus}");
        }
        // As the S20 FE's recovery lists them.
        for bus in ["18590000.qcom,devfreq-l3:qcom,cpu4-cpu-l3-lat", "soc:qcom,cpu4-cpu-ddr-latfloor", "soc:qcom,cpu0-llcc-ddr-lat"] {
            assert!(is_bus(bus), "{bus}");
        }
        for other in [
            "3d00000.qcom,kgsl-3d0",
            "soc:qcom,gpubw",
            "soc:qcom,kgsl-busmon",
            "platform",
            "soc:qcom,npu-npu-ddr-latfloor",
            "soc:qcom,npudsp-npu-ddr-bw",
            "18590000.qcom,devfreq-l3:qcom,cdsp-cdsp-l3-lat",
            "soc:qcom,snoc_cnoc_keepalive",
        ] {
            assert!(!is_bus(other), "{other}");
        }
        assert!(is_usb("a600000.dwc3") && is_usb("dwc3"));
        assert!(!is_usb("dwc3_msm_hs_phy") && !is_usb("dwc3-msm"));
    }

    #[test]
    fn frequencies_are_read_per_cluster() {
        let (cpufreq, _) = phone("freq", &[("policy0", "walt"), ("policy4", "walt")], "Y");
        assert_eq!(frequencies_in(&cpufreq), vec![("policy0".to_string(), 1_804_800), ("policy4".to_string(), 1_804_800)]);
        fs::remove_dir_all(cpufreq.parent().unwrap()).unwrap();
    }

    #[test]
    fn a_cluster_runs_qualcomm_s_governor_where_it_has_it_and_the_kernel_s_otherwise() {
        assert_eq!(governor("walt conservative powersave performance schedutil \n"), Some("walt"));
        assert_eq!(governor("conservative ondemand userspace powersave performance schedutil"), Some("schedutil"));
        assert_eq!(governor("performance"), None);
        assert_eq!(governor("walty schedutilx"), None, "a name is matched whole");
    }
}
