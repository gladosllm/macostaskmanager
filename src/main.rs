use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::mpsc;
use std::thread;
use std::time::{Duration, Instant};

use eframe::egui::{
    self, Align, Align2, Color32, CornerRadius, FontId, Layout, Margin, Pos2, Rect, RichText, Sense,
    Shape, Stroke, Vec2,
};
use egui_extras::{Column, TableBuilder};
use sysinfo::{
    Components, Disks, Networks, Pid, ProcessRefreshKind, ProcessesToUpdate, System, UpdateKind, Users,
};

const HISTORY: usize = 60;
const ACCENT: Color32 = Color32::from_rgb(10, 132, 255);
const CPU_COLOR: Color32 = Color32::from_rgb(64, 156, 255);
const MEM_COLOR: Color32 = Color32::from_rgb(191, 90, 242);
const DISK_COLOR: Color32 = Color32::from_rgb(48, 209, 88);
const GPU_COLOR: Color32 = Color32::from_rgb(255, 105, 180);
const NET_COLOR: Color32 = Color32::from_rgb(255, 159, 10);
const USER_COLOR: Color32 = Color32::from_rgb(48, 209, 88);
const APP_COLOR: Color32 = Color32::from_rgb(64, 156, 255);
const SYS_COLOR: Color32 = Color32::from_rgb(150, 150, 158);
const WARN_COLOR: Color32 = Color32::from_rgb(255, 214, 10);
const CRIT_COLOR: Color32 = Color32::from_rgb(255, 105, 97);
const OK_COLOR: Color32 = Color32::from_rgb(48, 209, 88);

const CARD_BG: Color32 = Color32::from_rgb(44, 44, 48);
const CARD_BORDER: Color32 = Color32::from_rgb(58, 58, 63);
const TEXT_DIM: Color32 = Color32::from_rgb(155, 155, 162);

const SYSTEM_PREFIXES: &[&str] = &[
    "/System/",
    "/usr/libexec/",
    "/usr/sbin/",
    "/usr/bin/",
    "/usr/lib/",
    "/sbin/",
    "/bin/",
    "/Library/Apple/",
];

const CRITICAL: &[&str] = &[
    "launchd",
    "kernel_task",
    "WindowServer",
    "loginwindow",
    "Dock",
    "Finder",
    "SystemUIServer",
    "coreservicesd",
    "launchservicesd",
    "opendirectoryd",
    "configd",
    "notifyd",
    "distnoted",
    "cfprefsd",
    "securityd",
    "trustd",
    "logd",
    "powerd",
    "diskarbitrationd",
    "fseventsd",
    "syslogd",
    "UserEventAgent",
    "hidd",
    "bluetoothd",
    "airportd",
    "mds",
    "coreaudiod",
    "usbd",
];

#[derive(PartialEq, Clone, Copy)]
enum Tab {
    Processes,
    Cpu,
    Memory,
    Disk,
    Network,
    Gpu,
}

#[derive(PartialEq, Clone, Copy)]
enum SortBy {
    Name,
    Origin,
    Crit,
    Cpu,
    Memory,
    Disk,
}

#[derive(PartialEq, Clone, Copy)]
enum Scope {
    All,
    User,
    App,
    System,
}

#[derive(Clone, PartialEq)]
enum Origin {
    User,
    App(String),
    System,
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Crit {
    Normal,
    System,
    Critical,
}

#[derive(Clone)]
struct Proc {
    key: String,
    pid: u32,
    pids: Vec<u32>,
    count: usize,
    name: String,
    app: String,
    origin: Origin,
    crit: Crit,
    parent: String,
    user: String,
    exe: String,
    cmd: String,
    cpu: f32,
    mem: u64,
    lead_mem: u64,
    disk: u64,
    run_time: u64,
}

#[derive(Clone)]
struct KillReq {
    name: String,
    pids: Vec<u32>,
    crit: Crit,
    count: usize,
}

impl From<&Proc> for KillReq {
    fn from(p: &Proc) -> Self {
        Self { name: p.name.clone(), pids: p.pids.clone(), crit: p.crit, count: p.count }
    }
}

struct Static {
    host: String,
    gpu_model: String,
    gpu_cores: u64,
    e_cores: usize,
    p_cores: usize,
}

struct Volume {
    mount: String,
    name: String,
    kind: String,
    removable: bool,
    read_only: bool,
    total: u64,
    avail: u64,
}

struct NetIf {
    label: String,
    ips: String,
    rx: u64,
    tx: u64,
    total_rx: u64,
    total_tx: u64,
}

#[derive(Default)]
struct Snapshot {
    procs: Vec<Proc>,
    cpu_brand: String,
    cpu_count: usize,
    cpu: f32,
    cores: Vec<f32>,
    freq: u64,
    used_mem: u64,
    total_mem: u64,
    used_swap: u64,
    total_swap: u64,
    disk_read: u64,
    disk_write: u64,
    net_down: u64,
    net_up: u64,
    cpu_temp: Option<f32>,
    ssd_temp: Option<f32>,
    gpu_util: Option<f32>,
    gpu_mem: u64,
    volumes: Vec<Volume>,
    nets: Vec<NetIf>,
    uptime: u64,
}

fn is_ru() -> bool {
    static RU: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *RU.get_or_init(|| {
        let langs = run("defaults", &["read", "-g", "AppleLanguages"]);
        let first = langs
            .lines()
            .nth(1)
            .map(|l| l.trim().trim_matches(|c| c == '"' || c == ',').to_lowercase())
            .filter(|l| !l.is_empty())
            .or_else(|| std::env::var("LANG").ok().map(|l| l.to_lowercase()))
            .unwrap_or_default();
        first.starts_with("ru")
    })
}

fn tr(ru: &'static str, en: &'static str) -> &'static str {
    if is_ru() { ru } else { en }
}

#[allow(deprecated)]
fn activity_monitor_used() -> Option<u64> {
    unsafe {
        let mut st: libc::vm_statistics64 = std::mem::zeroed();
        let mut count = libc::HOST_VM_INFO64_COUNT;
        let r = libc::host_statistics64(
            libc::mach_host_self(),
            libc::HOST_VM_INFO64,
            &mut st as *mut _ as libc::host_info64_t,
            &mut count,
        );
        if r != 0 {
            return None;
        }
        let page = libc::sysconf(libc::_SC_PAGESIZE) as u64;
        let total = sysctl_u64(b"hw.memsize\0")?;
        let not_used = st.external_page_count as u64 + st.free_count as u64 + st.speculative_count as u64;
        Some(total.saturating_sub(not_used * page))
    }
}

fn sysctl_u64(name: &[u8]) -> Option<u64> {
    let mut v: u64 = 0;
    let mut len = std::mem::size_of::<u64>();
    let r = unsafe {
        libc::sysctlbyname(name.as_ptr().cast(), &mut v as *mut _ as *mut libc::c_void, &mut len, std::ptr::null_mut(), 0)
    };
    (r == 0).then_some(v)
}

fn run(cmd: &str, args: &[&str]) -> String {
    std::process::Command::new(cmd)
        .args(args)
        .output()
        .map(|o| String::from_utf8_lossy(&o.stdout).into_owned())
        .unwrap_or_default()
}

fn num_after(s: &str, key: &str) -> Option<u64> {
    let i = s.find(key)? + key.len();
    let t: String = s[i..]
        .chars()
        .skip_while(|c| *c == ' ' || *c == '=')
        .take_while(|c| c.is_ascii_digit())
        .collect();
    t.parse().ok()
}

fn gpu_dump() -> String {
    run("ioreg", &["-r", "-d", "1", "-w0", "-c", "IOAccelerator"])
}

fn read_static() -> Static {
    let gpu = gpu_dump();
    let gpu_model = gpu
        .find("\"model\" = \"")
        .map(|i| {
            let r = &gpu[i + 11..];
            r[..r.find('"').unwrap_or(0)].to_string()
        })
        .unwrap_or_default();
    let gpu_cores = num_after(&gpu, "\"gpu-core-count\"").unwrap_or(0);

    let total = std::thread::available_parallelism().map_or(1, |n| n.get());
    let sc = run(
        "sysctl",
        &["-n", "hw.nperflevels", "hw.perflevel0.logicalcpu", "hw.perflevel1.logicalcpu", "hw.perflevel1.name"],
    );
    let l: Vec<&str> = sc.lines().collect();
    let (p_cores, e_cores) = if l.len() == 4 && l[3].trim() == "Efficiency" {
        (l[1].trim().parse().unwrap_or(total), l[2].trim().parse().unwrap_or(0))
    } else {
        (total, 0)
    };
    Static {
        host: System::host_name().unwrap_or_default(),
        gpu_model,
        gpu_cores,
        e_cores,
        p_cores,
    }
}

fn hardware_ports() -> HashMap<String, String> {
    let out = run("networksetup", &["-listallhardwareports"]);
    let mut m = HashMap::new();
    let mut port = String::new();
    for l in out.lines() {
        if let Some(p) = l.strip_prefix("Hardware Port: ") {
            port = p.trim().to_string();
        } else if let Some(d) = l.strip_prefix("Device: ") {
            m.insert(d.trim().to_string(), port.clone());
        }
    }
    m
}

fn detect_vpn() -> (Option<String>, Option<String>) {
    let routes = run("netstat", &["-rn", "-f", "inet"]);
    let iface = routes.lines().find_map(|l| {
        let c: Vec<&str> = l.split_whitespace().collect();
        if c.first() == Some(&"default") {
            c.last().filter(|i| i.starts_with("utun")).map(|s| s.to_string())
        } else {
            None
        }
    });
    let nc = run("scutil", &["--nc", "list"]);
    let name = nc.lines().find(|l| l.contains("(Connected)")).and_then(|l| {
        let a = l.find('"')?;
        let b = l[a + 1..].find('"')?;
        Some(l[a + 1..a + 1 + b].to_string())
    });
    (iface, name)
}

fn spawn_sampler(ctx: egui::Context) -> mpsc::Receiver<Snapshot> {
    let (tx, rx) = mpsc::channel();
    thread::spawn(move || {
        let mut sys = System::new_all().expect("sysinfo");
        let mut comps = Components::new_with_refreshed_list().expect("components");
        let mut disks = Disks::new_with_refreshed_list().expect("disks");
        let mut nets = Networks::new_with_refreshed_list().expect("networks");
        let users = Users::new_with_refreshed_list().expect("users");
        let kind = ProcessRefreshKind::nothing()
            .with_cpu()
            .with_memory()
            .with_disk_usage()
            .with_exe(UpdateKind::OnlyIfNotSet)
            .with_user(UpdateKind::OnlyIfNotSet)
            .with_cmd(UpdateKind::OnlyIfNotSet);
        let me_pid = Pid::from_u32(std::process::id());
        let ports = hardware_ports();
        let mut vpn: (Option<String>, Option<String>) = (None, None);
        let mut tick = 0u32;
        let mut next = Instant::now();
        loop {
            if tick % 5 == 0 {
                vpn = detect_vpn();
            }
            tick += 1;
            sys.refresh_cpu_usage();
            sys.refresh_memory();
            sys.refresh_processes_specifics(ProcessesToUpdate::All, true, kind);
            comps.refresh(true);
            disks.refresh(true);
            nets.refresh(true);

            let me = sys.process(me_pid).and_then(|p| p.user_id().cloned());
            let (mut rd, mut wr) = (0u64, 0u64);
            let mut procs = Vec::with_capacity(sys.processes().len());
            for (pid, p) in sys.processes() {
                let du = p.disk_usage();
                rd += du.read_bytes;
                wr += du.written_bytes;
                let uid = p.user_id();
                let user = uid
                    .and_then(|u| users.get_user_by_id(u))
                    .map(|u| u.name().to_string())
                    .unwrap_or_default();
                let is_me = uid.is_some() && uid == me.as_ref();
                let name = p.name().to_string_lossy().into_owned();
                let exe = p.exe().map(|e| e.display().to_string()).unwrap_or_default();
                let ppid = p.parent().map(|x| x.as_u32());
                let parent = ppid
                    .and_then(|x| sys.process(Pid::from_u32(x)))
                    .map(|pp| pp.name().to_string_lossy().into_owned())
                    .unwrap_or_default();
                let (origin, crit) = classify(pid.as_u32(), &name, &exe, &user, is_me, ppid, &parent);
                let cmd = p.cmd().iter().map(|c| c.to_string_lossy()).collect::<Vec<_>>().join(" ");
                procs.push(Proc {
                    key: format!("p{}", pid.as_u32()),
                    pid: pid.as_u32(),
                    pids: vec![pid.as_u32()],
                    count: 1,
                    app: app_name(&exe, &name),
                    name,
                    origin,
                    crit,
                    parent,
                    user,
                    exe,
                    cmd,
                    cpu: p.cpu_usage(),
                    mem: p.memory(),
                    lead_mem: p.memory(),
                    disk: du.read_bytes + du.written_bytes,
                    run_time: p.run_time(),
                });
            }

            let (mut cpu_temp, mut ssd_temp): (Option<f32>, Option<f32>) = (None, None);
            for c in comps.iter() {
                let Some(v) = c.temperature() else { continue };
                if !(v > 0.0 && v < 150.0) {
                    continue;
                }
                let l = c.label();
                if l.contains("tdie") {
                    cpu_temp = Some(cpu_temp.map_or(v, |m| m.max(v)));
                } else if l.contains("NAND") {
                    ssd_temp = Some(v);
                }
            }

            let mut seen: HashSet<(u64, u64)> = HashSet::new();
            let volumes = disks
                .iter()
                .filter(|d| d.total_space() > 0 && seen.insert((d.total_space(), d.available_space())))
                .map(|d| Volume {
                    mount: d.mount_point().display().to_string(),
                    name: d.name().to_string_lossy().into_owned(),
                    kind: format!("{:?}", d.kind()),
                    removable: d.is_removable(),
                    read_only: d.is_read_only(),
                    total: d.total_space(),
                    avail: d.available_space(),
                })
                .collect();

            let mut netifs: Vec<NetIf> = nets
                .iter()
                .filter_map(|(name, n)| {
                    let name = name.to_string_lossy().into_owned();
                    let ips: Vec<String> =
                        n.ip_networks().iter().filter(|i| i.addr.is_ipv4()).map(|i| i.addr.to_string()).collect();
                    let is_vpn = vpn.0.as_deref() == Some(name.as_str());
                    if name.starts_with("lo") || (ips.is_empty() && !is_vpn) {
                        return None;
                    }
                    let label = if let Some(port) = ports.get(&name) {
                        format!("{name} ({port})")
                    } else if is_vpn {
                        match &vpn.1 {
                            Some(v) => format!("{name} ({v} VPN)"),
                            None => format!("{name} (VPN)"),
                        }
                    } else {
                        name
                    };
                    Some(NetIf {
                        label,
                        ips: ips.join(", "),
                        rx: n.received(),
                        tx: n.transmitted(),
                        total_rx: n.total_received(),
                        total_tx: n.total_transmitted(),
                    })
                })
                .collect();
            netifs.sort_by(|a, b| a.label.cmp(&b.label));
            let real = |n: &&NetIf| !n.label.starts_with("utun");

            let gpu = gpu_dump();
            let snap = Snapshot {
                procs,
                cpu_brand: sys.cpus().first().map(|c| c.brand().to_string()).unwrap_or_default(),
                cpu_count: sys.cpus().len(),
                cpu: sys.global_cpu_usage(),
                cores: sys.cpus().iter().map(|c| c.usage()).collect(),
                freq: sys.cpus().first().map_or(0, |c| c.frequency()),
                used_mem: activity_monitor_used().unwrap_or_else(|| sys.used_memory()),
                total_mem: sys.total_memory(),
                used_swap: sys.used_swap(),
                total_swap: sys.total_swap(),
                disk_read: rd,
                disk_write: wr,
                net_down: netifs.iter().filter(real).map(|n| n.rx).sum(),
                net_up: netifs.iter().filter(real).map(|n| n.tx).sum(),
                cpu_temp,
                ssd_temp,
                gpu_util: num_after(&gpu, "\"Device Utilization %\"").map(|v| v as f32),
                gpu_mem: num_after(&gpu, "\"In use system memory\"").unwrap_or(0),
                volumes,
                nets: netifs,
                uptime: System::uptime().unwrap_or(0),
            };
            if tx.send(snap).is_err() {
                break;
            }
            ctx.request_repaint();
            next += Duration::from_secs(1);
            let now = Instant::now();
            if next > now {
                thread::sleep(next - now);
            } else {
                next = now;
            }
        }
    });
    rx
}

fn elevated_kill(pids: &[u32], force: bool) -> Result<(), String> {
    let list = pids.iter().map(|p| p.to_string()).collect::<Vec<_>>().join(" ");
    let script = format!(
        "do shell script \"kill -{} {}\" with administrator privileges",
        if force { "KILL" } else { "TERM" },
        list
    );
    let out = std::process::Command::new("osascript").args(["-e", &script]).output().map_err(|e| e.to_string())?;
    if out.status.success() {
        return Ok(());
    }
    let err = String::from_utf8_lossy(&out.stderr);
    Err(if err.contains("-128") { "cancel".into() } else { err.trim().to_string() })
}

fn send_signal(pid: u32, force: bool) -> Result<(), i32> {
    let sig = if force { libc::SIGKILL } else { libc::SIGTERM };
    let r = unsafe { libc::kill(pid as i32, sig) };
    if r == 0 {
        Ok(())
    } else {
        Err(std::io::Error::last_os_error().raw_os_error().unwrap_or(0))
    }
}

struct App {
    rx: mpsc::Receiver<Snapshot>,
    snap: Snapshot,
    stat: Static,
    self_pid: u32,
    tab: Tab,
    sort_by: SortBy,
    sort_desc: bool,
    scope: Scope,
    grouped: bool,
    filter: String,
    selected: Option<String>,
    pending_kill: Option<KillReq>,
    status: Option<(String, bool, Instant)>,
    cpu_hist: VecDeque<f32>,
    core_hist: Vec<VecDeque<f32>>,
    mem_hist: VecDeque<f32>,
    disk_hist: VecDeque<f32>,
    disk_read_hist: VecDeque<f32>,
    disk_write_hist: VecDeque<f32>,
    net_down_hist: VecDeque<f32>,
    net_up_hist: VecDeque<f32>,
    gpu_hist: VecDeque<f32>,
    net_by_traffic: bool,
    cores_open: bool,
    kill_tx: mpsc::Sender<(String, Result<(), String>)>,
    kill_rx: mpsc::Receiver<(String, Result<(), String>)>,
}

fn push(h: &mut VecDeque<f32>, v: f32) {
    if h.len() >= HISTORY {
        h.pop_front();
    }
    h.push_back(v);
}

fn fmt_bytes(b: f64) -> String {
    let u: [&str; 5] = if is_ru() { ["Б", "КБ", "МБ", "ГБ", "ТБ"] } else { ["B", "KB", "MB", "GB", "TB"] };
    let mut v = b;
    let mut i = 0;
    while v >= 1024.0 && i < u.len() - 1 {
        v /= 1024.0;
        i += 1;
    }
    if i == 0 {
        format!("{:.0} {}", v, u[i])
    } else {
        format!("{:.1} {}", v, u[i])
    }
}

fn fmt_rate(b: f64) -> String {
    format!("{}/{}", fmt_bytes(b), tr("с", "s"))
}

fn fmt_uptime(s: u64) -> String {
    if s >= 86400 {
        format!("{} {} {} {}", s / 86400, tr("д", "d"), (s / 3600) % 24, tr("ч", "h"))
    } else if s >= 3600 {
        format!("{} {} {} {}", s / 3600, tr("ч", "h"), (s / 60) % 60, tr("мин", "min"))
    } else {
        format!("{} {}", s / 60, tr("мин", "min"))
    }
}

fn heat(v: f32, scale: f32) -> Color32 {
    let a = (v / scale).clamp(0.0, 1.0);
    Color32::from_rgba_unmultiplied(255, 190, 0, (a * 120.0) as u8)
}

fn temp_color(v: f32) -> Color32 {
    if v < 60.0 {
        OK_COLOR
    } else if v < 75.0 {
        WARN_COLOR
    } else if v < 90.0 {
        Color32::from_rgb(255, 159, 10)
    } else {
        CRIT_COLOR
    }
}

fn origin_short(o: &Origin) -> String {
    match o {
        Origin::User => tr("Вы", "You").into(),
        Origin::App(n) if n.is_empty() => tr("Приложение", "App").into(),
        Origin::App(n) => format!("{}: {n}", tr("Приложение", "App")),
        Origin::System => tr("Система", "System").into(),
    }
}

fn origin_color(o: &Origin) -> Color32 {
    match o {
        Origin::User => USER_COLOR,
        Origin::App(_) => APP_COLOR,
        Origin::System => SYS_COLOR,
    }
}

fn origin_long(p: &Proc) -> String {
    match &p.origin {
        Origin::User => tr("Запущен вами вручную: из Dock, Finder, Launchpad или терминала.", "Launched by you: from Dock, Finder, Launchpad or Terminal.").into(),
        Origin::App(n) => {
            if is_ru() {
                format!("Запущен другим приложением или процессом: «{n}». Обычно это его вспомогательный процесс.")
            } else {
                format!("Launched by another app or process: «{n}». Usually its helper process.")
            }
        }
        Origin::System => tr("Запущен системой (macOS) или от имени администратора.", "Launched by the system (macOS) or as administrator.").into(),
    }
}

fn crit_text(c: Crit) -> RichText {
    match c {
        Crit::Critical => RichText::new(tr("● Критичный", "● Critical")).color(CRIT_COLOR).strong(),
        Crit::System => RichText::new(tr("● Системный", "● System")).color(WARN_COLOR),
        Crit::Normal => RichText::new(tr("● Обычный", "● Normal")).color(TEXT_DIM),
    }
}

fn crit_long(c: Crit) -> (&'static str, Color32) {
    match c {
        Crit::Critical => (
            tr("Критичный системный процесс. Его завершение может вызвать зависание, перезапуск интерфейса или выход из системы.", "Critical system process. Terminating it can freeze the system, restart the interface or log you out."),
            CRIT_COLOR,
        ),
        Crit::System => (
            tr("Системный процесс. macOS обычно перезапускает его сама, но часть функций может временно перестать работать.", "System process. macOS usually restarts it, but some features may stop working for a while."),
            WARN_COLOR,
        ),
        Crit::Normal => (
            tr("Обычный процесс. Для системы безопасно, но несохранённые данные в приложении будут потеряны.", "Regular process. Safe for the system, but unsaved data in the app will be lost."),
            USER_COLOR,
        ),
    }
}

fn app_name(exe: &str, name: &str) -> String {
    if let Some(i) = exe.find(".app/") {
        let start = exe[..i].rfind('/').map_or(0, |s| s + 1);
        return exe[start..i].to_string();
    }
    name.to_string()
}

fn classify(pid: u32, name: &str, exe: &str, user: &str, is_me: bool, ppid: Option<u32>, parent: &str) -> (Origin, Crit) {
    let sys_path = SYSTEM_PREFIXES.iter().any(|p| exe.starts_with(p));
    let launchd_child = matches!(ppid, None | Some(0) | Some(1));
    let system = pid <= 1 || user == "root" || !is_me || (sys_path && launchd_child);
    if system {
        let crit = if pid <= 1 || CRITICAL.contains(&name) { Crit::Critical } else { Crit::System };
        (Origin::System, crit)
    } else if launchd_child {
        (Origin::User, Crit::Normal)
    } else {
        (Origin::App(parent.to_string()), Crit::Normal)
    }
}

fn group(procs: &[Proc]) -> Vec<Proc> {
    let mut m: HashMap<String, Proc> = HashMap::new();
    for p in procs {
        m.entry(p.app.clone())
            .and_modify(|g| {
                if p.mem > g.lead_mem {
                    g.lead_mem = p.mem;
                    g.exe = p.exe.clone();
                    g.cmd = p.cmd.clone();
                    g.parent = p.parent.clone();
                    g.user = p.user.clone();
                    g.pid = p.pid;
                }
                g.cpu += p.cpu;
                g.mem += p.mem;
                g.disk += p.disk;
                g.pids.push(p.pid);
                g.count += 1;
                g.crit = g.crit.max(p.crit);
                g.run_time = g.run_time.max(p.run_time);
                if p.origin == Origin::User {
                    g.origin = Origin::User;
                } else if g.origin == Origin::System && matches!(p.origin, Origin::App(_)) {
                    g.origin = p.origin.clone();
                }
            })
            .or_insert_with(|| {
                let mut c = p.clone();
                c.key = format!("g{}", p.app);
                c.name = p.app.clone();
                c.lead_mem = p.mem;
                c
            });
    }
    m.into_values().collect()
}

fn origin_rank(o: &Origin) -> u8 {
    match o {
        Origin::User => 0,
        Origin::App(_) => 1,
        Origin::System => 2,
    }
}

fn sort_view(view: &mut Vec<&Proc>, by: SortBy, desc: bool) {
    view.sort_by(|a, b| {
        let o = match by {
            SortBy::Name => a.name.to_lowercase().cmp(&b.name.to_lowercase()),
            SortBy::Origin => origin_rank(&a.origin).cmp(&origin_rank(&b.origin)),
            SortBy::Crit => a.crit.cmp(&b.crit),
            SortBy::Cpu => a.cpu.total_cmp(&b.cpu),
            SortBy::Memory => a.mem.cmp(&b.mem),
            SortBy::Disk => a.disk.cmp(&b.disk),
        };
        if desc { o.reverse() } else { o }
    });
}

// ── Оформление ────────────────────────────────────────────────────────────

fn install_style(ctx: &egui::Context) {
    ctx.set_theme(egui::ThemePreference::Dark);
    let mut v = egui::Visuals::dark();
    v.panel_fill = Color32::from_rgb(28, 28, 30);
    v.window_fill = Color32::from_rgb(34, 34, 37);
    v.extreme_bg_color = Color32::from_rgb(22, 22, 24);
    v.faint_bg_color = Color32::from_rgb(39, 39, 43);
    v.selection.bg_fill = ACCENT.gamma_multiply(0.6);
    v.selection.stroke = Stroke::new(1.0, Color32::WHITE);
    for w in [
        &mut v.widgets.noninteractive,
        &mut v.widgets.inactive,
        &mut v.widgets.hovered,
        &mut v.widgets.active,
        &mut v.widgets.open,
    ] {
        w.corner_radius = CornerRadius::same(8);
    }
    v.widgets.noninteractive.bg_stroke = Stroke::new(1.0, CARD_BORDER);
    v.widgets.inactive.weak_bg_fill = Color32::from_rgb(50, 50, 55);
    v.widgets.hovered.weak_bg_fill = Color32::from_rgb(62, 62, 68);
    v.widgets.active.weak_bg_fill = Color32::from_rgb(72, 72, 78);
    v.widgets.inactive.bg_fill = Color32::from_rgb(46, 46, 50);
    v.widgets.hovered.bg_fill = Color32::from_rgb(56, 56, 61);
    ctx.all_styles_mut(|style| {
        style.visuals = v.clone();
        style.spacing.item_spacing = egui::vec2(8.0, 8.0);
        style.spacing.button_padding = egui::vec2(10.0, 5.0);
        style.spacing.interact_size.y = 22.0;
    });
}

fn card(ui: &mut egui::Ui, title: &str, add: impl FnOnce(&mut egui::Ui)) {
    egui::Frame::new()
        .fill(CARD_BG)
        .stroke(Stroke::new(1.0, CARD_BORDER))
        .corner_radius(CornerRadius::same(12))
        .inner_margin(Margin::symmetric(14, 12))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            if !title.is_empty() {
                ui.label(RichText::new(title).size(12.0).color(TEXT_DIM).strong());
                ui.add_space(6.0);
            }
            add(ui);
        });
    ui.add_space(10.0);
}

fn switch(ui: &mut egui::Ui, on: &mut bool) -> egui::Response {
    let (rect, mut resp) = ui.allocate_exact_size(Vec2::new(40.0, 22.0), Sense::click());
    if ui.is_rect_visible(rect) {
        let t = ui.ctx().animate_bool(resp.id, *on);
        let track = if *on { ACCENT } else { Color32::from_rgb(78, 78, 84) };
        ui.painter().rect_filled(rect, 11.0, track);
        let x = egui::lerp((rect.left() + 11.0)..=(rect.right() - 11.0), t);
        let shadow = Rect::from_center_size(Pos2::new(x, rect.center().y + 0.5), Vec2::splat(19.0));
        ui.painter().circle_filled(shadow.center(), 9.5, Color32::from_black_alpha(60));
        ui.painter().circle_filled(Pos2::new(x, rect.center().y), 9.0, Color32::WHITE);
    }
    if resp.clicked() {
        *on = !*on;
        resp.mark_changed();
    }
    resp.on_hover_cursor(egui::CursorIcon::PointingHand)
}

fn switch_row(ui: &mut egui::Ui, label: &str, on: &mut bool) -> bool {
    let mut changed = false;
    ui.horizontal(|ui| {
        if ui.add(egui::Label::new(RichText::new(label)).sense(Sense::click())).clicked() {
            *on = !*on;
            changed = true;
        }
        if switch(ui, on).changed() {
            changed = true;
        }
    });
    changed
}

fn stat_tile(ui: &mut egui::Ui, label: &str, value: String, sub: &str, color: Color32) {
    egui::Frame::new()
        .fill(Color32::from_rgb(38, 38, 42))
        .corner_radius(CornerRadius::same(10))
        .inner_margin(Margin::symmetric(12, 8))
        .show(ui, |ui| {
            ui.set_min_width((ui.available_width()).min(140.0));
            ui.vertical(|ui| {
                ui.label(RichText::new(label).size(11.0).color(TEXT_DIM));
                ui.label(RichText::new(value).size(22.0).color(color).strong());
                if !sub.is_empty() {
                    ui.label(RichText::new(sub).size(11.0).color(TEXT_DIM));
                }
            });
        });
}

fn bar(ui: &mut egui::Ui, frac: f32, color: Color32, text: impl Into<egui::WidgetText>, width: f32) {
    ui.add(
        egui::ProgressBar::new(frac.clamp(0.0, 1.0))
            .fill(color.gamma_multiply(0.9))
            .corner_radius(CornerRadius::same(6))
            .desired_width(width)
            .text(text),
    );
}

fn plot(painter: &egui::Painter, rect: Rect, data: &VecDeque<f32>, max: f32, color: Color32, detailed: bool) {
    let painter = &painter.with_clip_rect(rect);
    let r = if detailed { 0 } else { 3 };
    painter.rect_filled(rect, r, Color32::from_rgb(22, 22, 25));
    if detailed {
        let grid = Stroke::new(1.0, color.gamma_multiply(0.16));
        for i in 1..10 {
            let x = rect.left() + rect.width() * i as f32 / 10.0;
            painter.line_segment([Pos2::new(x, rect.top()), Pos2::new(x, rect.bottom())], grid);
        }
        for i in 1..4 {
            let y = rect.top() + rect.height() * i as f32 / 4.0;
            painter.line_segment([Pos2::new(rect.left(), y), Pos2::new(rect.right(), y)], grid);
        }
    }
    let inner = rect.shrink(1.5);
    let step = inner.width() / (HISTORY - 1) as f32;
    let max = max.max(0.001);
    let pts: Vec<Pos2> = data
        .iter()
        .enumerate()
        .map(|(i, v)| {
            let x = inner.right() - step * (data.len() - 1 - i) as f32;
            let y = inner.bottom() - (v / max).clamp(0.0, 1.0) * inner.height();
            Pos2::new(x, y)
        })
        .collect();
    for w in pts.windows(2) {
        painter.add(Shape::convex_polygon(
            vec![w[0], w[1], Pos2::new(w[1].x, inner.bottom()), Pos2::new(w[0].x, inner.bottom())],
            color.gamma_multiply(0.28),
            Stroke::NONE,
        ));
    }
    if pts.len() > 1 {
        painter.add(Shape::line(pts, Stroke::new(if detailed { 1.6 } else { 1.0 }, color)));
    }
    painter.rect_stroke(
        rect,
        r,
        Stroke::new(1.0, color.gamma_multiply(if detailed { 0.55 } else { 0.35 })),
        egui::StrokeKind::Inside,
    );
}

fn graph_with(ui: &mut egui::Ui, data: &VecDeque<f32>, max: f32, color: Color32, height: f32, caption: &str) {
    if !caption.is_empty() {
        ui.label(RichText::new(caption).size(11.0).color(TEXT_DIM));
    }
    let width = ui.available_width();
    let (rect, _) = ui.allocate_exact_size(Vec2::new(width, height), Sense::hover());
    plot(&ui.painter_at(rect), rect, data, max, color, true);
}

fn auto_max(hist: &[&VecDeque<f32>], floor: f32) -> f32 {
    let m = hist.iter().flat_map(|h| h.iter().cloned()).fold(floor, f32::max);
    let p = 10f32.powf(m.log10().floor());
    for k in [1.0, 2.0, 5.0, 10.0] {
        if m <= k * p {
            return k * p;
        }
    }
    10.0 * p
}
fn core_group(ui: &mut egui::Ui, title: &str, start: usize, hist: &[VecDeque<f32>]) {
    ui.label(RichText::new(title).size(13.0).strong());
    ui.add_space(4.0);
    let cols = 5usize;
    let gap = 8.0;
    let w = ((ui.available_width() - gap * (cols as f32 - 1.0)) / cols as f32).floor().max(60.0);
    for (i, chunk) in hist.chunks(cols).enumerate() {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = gap;
            for (j, h) in chunk.iter().enumerate() {
                let n = start + i * cols + j;
                ui.allocate_ui_with_layout(Vec2::new(w, 64.0), Layout::top_down(Align::LEFT), |ui| {
                    ui.set_width(w);
                    let cur = h.back().copied().unwrap_or(0.0);
                    ui.add(egui::Label::new(RichText::new(format!("{} {} · {cur:.0}%", tr("Ядро", "Core"), n + 1)).size(10.0).color(TEXT_DIM)).truncate());
                    let (rect, _) = ui.allocate_exact_size(Vec2::new(w, 44.0), Sense::hover());
                    plot(&ui.painter_at(rect), rect, h, 100.0, CPU_COLOR, false);
                });
            }
        });
        ui.add_space(4.0);
    }
}

fn temp_tile(ui: &mut egui::Ui, label: &str, t: Option<f32>) {
    match t {
        Some(v) => stat_tile(ui, label, format!("{v:.0} °C"), "", temp_color(v)),
        None => stat_tile(ui, label, tr("н/д", "n/a").into(), "", TEXT_DIM),
    }
}

impl Scope {
    fn matches(self, o: &Origin) -> bool {
        match self {
            Scope::All => true,
            Scope::User => matches!(o, Origin::User),
            Scope::App => matches!(o, Origin::App(_)),
            Scope::System => matches!(o, Origin::System),
        }
    }
}

impl App {
    fn new(ctx: egui::Context) -> Self {
        let stat = read_static();
        let cores = stat.e_cores + stat.p_cores;
        let (kill_tx, kill_rx) = mpsc::channel();
        Self {
            rx: spawn_sampler(ctx),
            snap: Snapshot::default(),
            stat,
            self_pid: std::process::id(),
            tab: Tab::Processes,
            sort_by: SortBy::Memory,
            sort_desc: true,
            scope: Scope::All,
            grouped: true,
            filter: String::new(),
            selected: None,
            pending_kill: None,
            status: None,
            cpu_hist: VecDeque::new(),
            core_hist: vec![VecDeque::new(); cores],
            mem_hist: VecDeque::new(),
            disk_hist: VecDeque::new(),
            disk_read_hist: VecDeque::new(),
            disk_write_hist: VecDeque::new(),
            net_down_hist: VecDeque::new(),
            net_up_hist: VecDeque::new(),
            gpu_hist: VecDeque::new(),
            net_by_traffic: false,
            cores_open: false,
            kill_tx,
            kill_rx,
        }
    }

    fn apply(&mut self, s: Snapshot) {
        push(&mut self.cpu_hist, s.cpu);
        if self.core_hist.len() != s.cores.len() {
            self.core_hist = vec![VecDeque::new(); s.cores.len()];
        }
        for (h, v) in self.core_hist.iter_mut().zip(&s.cores) {
            push(h, *v);
        }
        push(&mut self.mem_hist, s.used_mem as f32 / s.total_mem.max(1) as f32 * 100.0);
        push(&mut self.disk_hist, (s.disk_read + s.disk_write) as f32);
        push(&mut self.disk_read_hist, s.disk_read as f32);
        push(&mut self.disk_write_hist, s.disk_write as f32);
        push(&mut self.net_down_hist, s.net_down as f32);
        push(&mut self.net_up_hist, s.net_up as f32);
        push(&mut self.gpu_hist, s.gpu_util.unwrap_or(0.0));
        self.snap = s;
    }

    fn selected_proc(&self) -> Option<Proc> {
        let key = self.selected.as_ref()?;
        if self.grouped {
            group(&self.snap.procs).into_iter().find(|p| &p.key == key)
        } else {
            self.snap.procs.iter().find(|p| &p.key == key).cloned()
        }
    }

    fn page_title(ui: &mut egui::Ui, title: &str, sub: &str) {
        ui.label(RichText::new(title).size(24.0).strong());
        if !sub.is_empty() {
            ui.label(RichText::new(sub).size(12.0).color(TEXT_DIM));
        }
        ui.add_space(8.0);
    }

    fn processes_ui(&mut self, ui: &mut egui::Ui) {
        let ncpu = self.snap.cpu_count.max(1) as f32;
        let total_mem = self.snap.total_mem.max(1) as f64;

        ui.horizontal(|ui| {
            ui.label(RichText::new(tr("Процессы", "Processes")).size(24.0).strong());
            if let Some((msg, ok, t)) = &self.status {
                if t.elapsed() < Duration::from_secs(10) {
                    ui.label(RichText::new(msg).size(12.0).color(if *ok { OK_COLOR } else { CRIT_COLOR }));
                }
            }
        });
        ui.label(
            RichText::new(format!(
                "{}: {} · {} {} {} {}",
                tr("Всего", "Total"),
                self.snap.procs.len(),
                tr("память занята", "memory used"),
                fmt_bytes(self.snap.used_mem as f64),
                tr("из", "of"),
                fmt_bytes(total_mem)
            ))
            .size(12.0)
            .color(TEXT_DIM),
        );
        ui.add_space(4.0);

        ui.horizontal(|ui| {
            ui.add(egui::TextEdit::singleline(&mut self.filter).hint_text(tr("Поиск по имени", "Search by name")).desired_width(220.0));
            ui.add_space(8.0);
            if switch_row(ui, tr("Объединять по приложению", "Group by app"), &mut self.grouped) {
                self.selected = None;
            }
        });

        let q = self.filter.to_lowercase();
        let all: Vec<Proc> = if self.grouped { group(&self.snap.procs) } else { self.snap.procs.clone() };
        let base: Vec<&Proc> = all.iter().filter(|p| q.is_empty() || p.name.to_lowercase().contains(&q)).collect();
        let count = |s: Scope| base.iter().filter(|p| s.matches(&p.origin)).count();
        let counts = [
            (Scope::All, tr("Все", "All"), base.len()),
            (Scope::User, tr("Запущены вами", "Launched by you"), count(Scope::User)),
            (Scope::App, tr("Запущены приложениями", "Launched by apps"), count(Scope::App)),
            (Scope::System, tr("Системные", "System"), count(Scope::System)),
        ];
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 6.0;
            for (s, label, n) in counts {
                let sel = self.scope == s;
                let b = egui::Button::new(RichText::new(format!("{label}  {n}")).size(12.0).color(Color32::WHITE))
                    .fill(if sel { ACCENT } else { Color32::from_rgb(48, 48, 52) })
                    .corner_radius(CornerRadius::same(8))
                    .min_size(Vec2::new(0.0, 26.0));
                if ui.add(b).clicked() {
                    self.scope = s;
                }
            }
        });
        ui.add_space(6.0);

        let mut view: Vec<&Proc> = base.iter().copied().filter(|p| self.scope.matches(&p.origin)).collect();
        sort_view(&mut view, self.sort_by, self.sort_desc);

        let mut kill_req: Option<KillReq> = None;
        let mut clicked: Option<String> = None;

        let self_pid = self.self_pid;
        let mut top: Vec<&Proc> = view.clone();
        top.sort_by(|a, b| b.mem.cmp(&a.mem));
        top.truncate(5);
        if !top.is_empty() {
            card(ui, tr("БОЛЬШЕ ВСЕГО ПАМЯТИ", "TOP MEMORY USERS"), |ui| {
                let maxm = top.first().map_or(1, |p| p.mem).max(1) as f32;
                for p in &top {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 10.0;
                        let label = if p.count > 1 { format!("{}  ×{}", p.name, p.count) } else { p.name.clone() };
                        let (nr, nresp) = ui.allocate_exact_size(Vec2::new(210.0, 26.0), Sense::click());
                        ui.painter_at(nr).text(nr.left_center(), Align2::LEFT_CENTER, label, FontId::proportional(13.0), Color32::WHITE);
                        if nresp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                            clicked = Some(p.key.clone());
                        }
                        let w = (ui.available_width() - 96.0 - ui.spacing().item_spacing.x).max(80.0);
                        let (br, _) = ui.allocate_exact_size(Vec2::new(w, 26.0), Sense::hover());
                        let bp = ui.painter_at(br);
                        bp.rect_filled(br, CornerRadius::same(6), Color32::from_rgb(20, 20, 22));
                        let fill = Rect::from_min_size(br.min, Vec2::new((br.width() * p.mem as f32 / maxm).max(6.0), br.height()));
                        bp.rect_filled(fill, CornerRadius::same(6), MEM_COLOR.gamma_multiply(0.9));
                        bp.text(
                            br.left_center() + Vec2::new(8.0, 0.0),
                            Align2::LEFT_CENTER,
                            format!("{} · {:.1}%", fmt_bytes(p.mem as f64), p.mem as f64 / total_mem * 100.0),
                            FontId::proportional(12.0),
                            Color32::WHITE,
                        );
                        let (kr, _) = ui.allocate_exact_size(Vec2::new(96.0, 26.0), Sense::hover());
                        let protected = p.pids.iter().all(|&x| x <= 1 || x == self_pid);
                        let resp = ui.put(
                            kr,
                            egui::Button::new(RichText::new(tr("Завершить", "Terminate")).color(Color32::WHITE))
                                .fill(CRIT_COLOR.gamma_multiply(0.75))
                                .corner_radius(CornerRadius::same(8)),
                        );
                        let resp = if protected { resp.on_hover_text(tr("Этот процесс завершить нельзя", "This process cannot be terminated")) } else { resp };
                        if resp.clicked() && !protected {
                            kill_req = Some(KillReq::from(*p));
                        }
                    });
                }
            });
        }

        let max_mem = view.iter().map(|p| p.mem).max().unwrap_or(1).max(1) as f32;
        let sel = self.selected.clone();
        let (sort_by, sort_desc) = (self.sort_by, self.sort_desc);
        let mut sort_click: Option<SortBy> = None;

        card(ui, "", |ui| {
            let h = (ui.available_height() - 20.0).max(140.0);
            TableBuilder::new(ui)
                .striped(true)
                .resizable(true)
                .sense(Sense::click())
                .cell_layout(Layout::left_to_right(Align::Center))
                .auto_shrink([false, false])
                .max_scroll_height(h)
                .column(Column::initial(270.0).at_least(120.0).clip(true))
                .column(Column::initial(200.0).at_least(90.0).clip(true))
                .column(Column::initial(110.0).at_least(80.0))
                .column(Column::initial(70.0).at_least(50.0))
                .column(Column::initial(130.0).at_least(80.0))
                .column(Column::remainder().at_least(60.0))
                .header(26.0, |mut header| {
                    for (label, key) in [
                        (tr("Имя", "Name"), SortBy::Name),
                        (tr("Кто запустил", "Launched by"), SortBy::Origin),
                        (tr("Важность", "Importance"), SortBy::Crit),
                        (tr("ЦП", "CPU"), SortBy::Cpu),
                        (tr("Память", "Memory"), SortBy::Memory),
                        (tr("Диск", "Disk"), SortBy::Disk),
                    ] {
                        header.col(|ui| {
                            let arrow = if sort_by == key {
                                if sort_desc { " ▼" } else { " ▲" }
                            } else {
                                ""
                            };
                            if ui.add(egui::Button::new(RichText::new(format!("{label}{arrow}")).size(11.0)).frame(false)).clicked() {
                                sort_click = Some(key);
                            }
                        });
                    }
                })
                .body(|body| {
                    body.rows(23.0, view.len(), |mut row| {
                        let p = view[row.index()];
                        row.set_selected(sel.as_deref() == Some(p.key.as_str()));
                        row.col(|ui| {
                            let (r, _) = ui.allocate_exact_size(Vec2::splat(10.0), Sense::hover());
                            ui.painter().circle_filled(r.center(), 4.0, origin_color(&p.origin));
                            let text = if p.count > 1 { format!("{}  ×{}", p.name, p.count) } else { p.name.clone() };
                            let l = ui.add(egui::Label::new(text).truncate());
                            if !p.exe.is_empty() {
                                l.on_hover_text(&p.exe);
                            }
                        });
                        row.col(|ui| {
                            ui.add(egui::Label::new(RichText::new(origin_short(&p.origin)).color(origin_color(&p.origin))).truncate());
                        });
                        row.col(|ui| {
                            ui.label(crit_text(p.crit));
                        });
                        row.col(|ui| {
                            let cpu = p.cpu / ncpu;
                            ui.label(RichText::new(format!("{cpu:.1}%")).background_color(heat(cpu, 50.0)));
                        });
                        row.col(|ui| {
                            let r = ui.max_rect();
                            let frac = p.mem as f32 / max_mem;
                            ui.painter().rect_filled(
                                Rect::from_min_size(r.min, Vec2::new(r.width() * frac, r.height())),
                                2.0,
                                MEM_COLOR.gamma_multiply(0.35),
                            );
                            ui.label(fmt_bytes(p.mem as f64));
                        });
                        row.col(|ui| {
                            ui.label(fmt_rate(p.disk as f64));
                        });
                        if row.response().clicked() {
                            clicked = Some(p.key.clone());
                        }
                    });
                });
        });

        if let Some(k) = sort_click {
            if self.sort_by == k {
                self.sort_desc = !self.sort_desc;
            } else {
                self.sort_by = k;
                self.sort_desc = !matches!(k, SortBy::Name | SortBy::Origin);
            }
        }
        if let Some(k) = clicked {
            self.selected = Some(k);
        }
        if let Some(r) = kill_req {
            self.pending_kill = Some(r);
        }
    }

    fn detail_ui(&mut self, ui: &mut egui::Ui, p: &Proc) {
        let protected = p.pids.iter().all(|&x| x <= 1 || x == self.self_pid);
        egui::Frame::new()
            .fill(Color32::from_rgb(34, 34, 37))
            .corner_radius(CornerRadius::same(12))
            .inner_margin(Margin::symmetric(14, 10))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal(|ui| {
                    ui.label(RichText::new(&p.name).size(16.0).strong());
                    if p.count > 1 {
                        ui.label(RichText::new(format!("{} {}", p.count, tr("процессов", "processes"))).size(12.0).color(TEXT_DIM));
                    }
                    ui.label(RichText::new(origin_short(&p.origin)).size(12.0).color(origin_color(&p.origin)).strong());
                    ui.label(crit_text(p.crit).size(12.0));
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        let btn = egui::Button::new(RichText::new(tr("Завершить процесс", "Terminate process")).color(Color32::WHITE))
                            .fill(CRIT_COLOR.gamma_multiply(0.75))
                            .corner_radius(CornerRadius::same(8));
                        if ui.add_enabled(!protected, btn).clicked() {
                            self.pending_kill = Some(KillReq::from(p));
                        }
                        if ui.button(tr("Скрыть", "Hide")).clicked() {
                            self.selected = None;
                        }
                    });
                });
                ui.label(RichText::new(origin_long(p)).size(12.0).color(TEXT_DIM));
                let (txt, color) = crit_long(p.crit);
                ui.label(RichText::new(txt).size(12.0).color(color));
                if protected {
                    ui.label(RichText::new(tr("Этот процесс завершить нельзя: launchd или сам диспетчер задач.", "This process cannot be terminated: launchd or the task manager itself.")).size(12.0).color(CRIT_COLOR));
                }
                ui.add_space(4.0);
                let pid_text = if p.count > 1 {
                    let mut s = p.pids.iter().take(8).map(|x| x.to_string()).collect::<Vec<_>>().join(", ");
                    if p.pids.len() > 8 {
                        s.push_str(", …");
                    }
                    s
                } else {
                    p.pid.to_string()
                };
                ui.label(
                    RichText::new(format!(
                        "PID {pid_text}   ·   {} {}   ·   {} {}   ·   {} {}",
                        tr("пользователь", "user"),
                        if p.user.is_empty() { tr("н/д", "n/a") } else { &p.user },
                        tr("родитель", "parent"),
                        if p.parent.is_empty() { tr("н/д", "n/a") } else { &p.parent },
                        tr("работает", "running"),
                        fmt_uptime(p.run_time)
                    ))
                    .size(11.0)
                    .color(TEXT_DIM),
                );
                if !p.exe.is_empty() {
                    ui.add(egui::Label::new(RichText::new(format!("{}: {}", tr("Путь", "Path"), p.exe)).size(11.0).color(TEXT_DIM)).truncate());
                }
            });
    }

    fn kill_dialog(&mut self, ctx: &egui::Context) {
        let Some(req) = self.pending_kill.clone() else { return };
        let mut choice: Option<Option<bool>> = None;
        egui::Window::new(tr("Завершить процесс?", "Terminate process?"))
            .anchor(Align2::CENTER_CENTER, [0.0, 0.0])
            .collapsible(false)
            .resizable(false)
            .show(ctx, |ui| {
                ui.set_max_width(430.0);
                let what = if req.count > 1 {
                    format!("«{}» {}: {}", req.name, tr("и все его процессы", "and all its processes"), req.count)
                } else {
                    format!("«{}»", req.name)
                };
                ui.label(RichText::new(what).size(15.0).strong());
                ui.add_space(4.0);
                let (txt, color) = crit_long(req.crit);
                ui.label(RichText::new(txt).size(12.0).color(color));
                ui.add_space(8.0);
                ui.add_space(10.0);
                ui.horizontal(|ui| {
                    if ui.button(tr("Завершить", "Terminate")).clicked() {
                        choice = Some(Some(false));
                    }
                    if ui
                        .add(egui::Button::new(RichText::new(tr("Принудительно", "Force quit")).color(Color32::WHITE)).fill(CRIT_COLOR.gamma_multiply(0.75)))
                        .clicked()
                    {
                        choice = Some(Some(true));
                    }
                    if ui.button(tr("Отмена", "Cancel")).clicked() {
                        choice = Some(None);
                    }
                });
            });
        let Some(choice) = choice else { return };
        self.pending_kill = None;
        let Some(force) = choice else { return };
        let mut denied: Vec<u32> = Vec::new();
        let mut gone = 0;
        let mut sent = 0;
        for pid in &req.pids {
            if *pid <= 1 || *pid == self.self_pid {
                continue;
            }
            match send_signal(*pid, force) {
                Ok(()) => sent += 1,
                Err(libc::EPERM) => denied.push(*pid),
                Err(_) => gone += 1,
            }
        }
        if sent == 0 && denied.is_empty() && gone == 0 {
            self.status = Some((tr("Этот процесс завершить нельзя", "This process cannot be terminated").into(), false, Instant::now()));
        } else if !denied.is_empty() {
            let (tx, ctx2, name) = (self.kill_tx.clone(), ctx.clone(), req.name.clone());
            thread::spawn(move || {
                let _ = tx.send((name, elevated_kill(&denied, force)));
                ctx2.request_repaint();
            });
            self.status = Some((tr("Введите пароль в окне macOS", "Enter your password in the macOS dialog").into(), true, Instant::now()));
        } else if gone > 0 && gone == req.pids.len() {
            self.status = Some((format!("«{}» {}", req.name, tr("уже завершён", "already terminated")), false, Instant::now()));
        } else {
            self.status = Some((format!("{}: {}", tr("Сигнал отправлен", "Signal sent"), req.name), true, Instant::now()));
        }
        self.selected = None;
    }

    fn cpu_ui(&mut self, ui: &mut egui::Ui) {
        egui::ScrollArea::vertical().auto_shrink([false, false]).id_salt("cpu_scroll").show(ui, |ui| {
            Self::page_title(ui, tr("ЦП", "CPU"), &self.snap.cpu_brand);
            card(ui, "", |ui| {
                graph_with(ui, &self.cpu_hist, 100.0, CPU_COLOR, 190.0, "");
                ui.add_space(8.0);
                ui.columns(4, |c| {
                    stat_tile(&mut c[0], tr("Загрузка", "Usage"), format!("{:.0}%", self.snap.cpu), "", CPU_COLOR);
                    stat_tile(&mut c[1], tr("Частота", "Frequency"), format!("{} {}", self.snap.freq, tr("МГц", "MHz")), "", CPU_COLOR);
                    temp_tile(&mut c[2], tr("Температура", "Temperature"), self.snap.cpu_temp);
                    stat_tile(&mut c[3], tr("Работает", "Uptime"), fmt_uptime(self.snap.uptime), "", CPU_COLOR);
                });
            });

            let total_cores = self.core_hist.len();
            let mut open = self.cores_open;
            card(ui, "", |ui| {
                let arrow = if open { "▼" } else { "▶" };
                let head = ui.add(
                    egui::Label::new(RichText::new(format!("{arrow}  {}: {total_cores}", tr("Ядра", "Cores"))).size(13.0).strong())
                        .sense(Sense::click()),
                );
                if head.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                    open = !open;
                }
                if !open {
                    return;
                }
                ui.add_space(6.0);
                let e = self.stat.e_cores.min(self.core_hist.len());
                if e == 0 {
                    core_group(ui, &format!("{} ({})", tr("Ядра", "Cores"), self.core_hist.len()), 0, &self.core_hist);
                } else {
                    core_group(ui, &format!("{} ({})", tr("Производительные", "Performance"), self.core_hist.len() - e), e, &self.core_hist[e..]);
                    ui.add_space(6.0);
                    core_group(ui, &format!("{} ({e})", tr("Энергоэффективные", "Efficiency")), 0, &self.core_hist[..e]);
                }
            });
            self.cores_open = open;
        });
    }

    fn gpu_ui(&mut self, ui: &mut egui::Ui) {
        egui::ScrollArea::vertical().auto_shrink([false, false]).id_salt("gpu_scroll").show(ui, |ui| {
            let sub = if self.stat.gpu_cores > 0 {
                format!("{} · {} {}", self.stat.gpu_model, self.stat.gpu_cores, tr("ядер", "cores"))
            } else {
                self.stat.gpu_model.clone()
            };
            Self::page_title(ui, tr("Видеокарта", "GPU"), &sub);
            card(ui, "", |ui| {
                graph_with(ui, &self.gpu_hist, 100.0, GPU_COLOR, 190.0, "");
                ui.add_space(8.0);
                ui.horizontal_wrapped(|ui| {
                    stat_tile(ui, tr("Загрузка", "Usage"), self.snap.gpu_util.map_or(tr("н/д", "n/a").into(), |v| format!("{v:.0}%")), "", GPU_COLOR);
                    stat_tile(ui, tr("Память", "Memory"), fmt_bytes(self.snap.gpu_mem as f64), "", MEM_COLOR);
                });
            });
        });
    }

    fn memory_ui(&mut self, ui: &mut egui::Ui) {
        let total = self.snap.total_mem.max(1) as f64;
        let used = self.snap.used_mem as f64;
        egui::ScrollArea::vertical().auto_shrink([false, false]).id_salt("mem_scroll").show(ui, |ui| {
            Self::page_title(ui, tr("Память", "Memory"), &format!("{} {}", tr("Всего", "Total"), fmt_bytes(total)));
            card(ui, "", |ui| {
                graph_with(ui, &self.mem_hist, 100.0, MEM_COLOR, 170.0, "");
                ui.add_space(8.0);
                ui.horizontal_wrapped(|ui| {
                    stat_tile(ui, tr("Занято", "Used"), fmt_bytes(used), &format!("{:.0}%", used / total * 100.0), MEM_COLOR);
                    stat_tile(ui, tr("Свободно", "Free"), fmt_bytes((total - used).max(0.0)), "", OK_COLOR);
                });
            });
            card(ui, tr("ФАЙЛ ПОДКАЧКИ", "SWAP"), |ui| {
                let st = self.snap.total_swap as f64;
                let su = self.snap.used_swap as f64;
                bar(
                    ui,
                    if st > 0.0 { (su / st) as f32 } else { 0.0 },
                    if su > 0.0 { WARN_COLOR } else { DISK_COLOR },
                    format!("{} {} {}", fmt_bytes(su), tr("из", "of"), fmt_bytes(st)),
                    ui.available_width().min(520.0),
                );
            });
        });
    }

    fn disk_ui(&mut self, ui: &mut egui::Ui) {
        egui::ScrollArea::vertical().auto_shrink([false, false]).id_salt("disk_scroll").show(ui, |ui| {
            Self::page_title(ui, tr("Диск", "Disk"), "");
            let max = auto_max(&[&self.disk_read_hist, &self.disk_write_hist], 1_048_576.0);
            card(ui, "", |ui| {
                graph_with(ui, &self.disk_read_hist, max, DISK_COLOR, 110.0, tr("Чтение", "Read"));
                ui.add_space(6.0);
                graph_with(ui, &self.disk_write_hist, max, ACCENT, 110.0, tr("Запись", "Write"));
                ui.add_space(8.0);
                ui.horizontal_wrapped(|ui| {
                    stat_tile(ui, tr("Чтение", "Read"), fmt_rate(self.snap.disk_read as f64), "", DISK_COLOR);
                    stat_tile(ui, tr("Запись", "Write"), fmt_rate(self.snap.disk_write as f64), "", ACCENT);
                    temp_tile(ui, tr("Температура SSD", "SSD temperature"), self.snap.ssd_temp);
                });
            });
            card(ui, tr("ТОМА", "VOLUMES"), |ui| {
                for v in &self.snap.volumes {
                    let used = v.total.saturating_sub(v.avail) as f64;
                    let total = v.total as f64;
                    ui.horizontal(|ui| {
                        ui.label(RichText::new(&v.mount).size(13.0).strong());
                        ui.label(
                            RichText::new(format!(
                                "{} · {}{}{}",
                                v.name,
                                v.kind,
                                if v.removable { tr(" · съёмный", " · removable") } else { "" },
                                if v.read_only { tr(" · только чтение", " · read-only") } else { "" },
                            ))
                            .size(11.0)
                            .color(TEXT_DIM),
                        );
                    });
                    bar(
                        ui,
                        (used / total) as f32,
                        if used / total > 0.9 { CRIT_COLOR } else { DISK_COLOR },
                        format!("{} {} {} {} · {} {}", tr("занято", "used"), fmt_bytes(used), tr("из", "of"), fmt_bytes(total), tr("свободно", "free"), fmt_bytes(v.avail as f64)),
                        ui.available_width(),
                    );
                    ui.add_space(8.0);
                }
            });
        });
    }

    fn network_ui(&mut self, ui: &mut egui::Ui) {
        egui::ScrollArea::vertical().auto_shrink([false, false]).id_salt("net_scroll").show(ui, |ui| {
            Self::page_title(ui, tr("Сеть", "Network"), "");
            let max = auto_max(&[&self.net_down_hist, &self.net_up_hist], 102_400.0);
            card(ui, "", |ui| {
                graph_with(ui, &self.net_down_hist, max, NET_COLOR, 110.0, tr("Приём", "Download"));
                ui.add_space(6.0);
                graph_with(ui, &self.net_up_hist, max, MEM_COLOR, 110.0, tr("Передача", "Upload"));
                ui.add_space(8.0);
                ui.horizontal_wrapped(|ui| {
                    stat_tile(ui, tr("Приём", "Download"), fmt_rate(self.snap.net_down as f64), "", NET_COLOR);
                    stat_tile(ui, tr("Передача", "Upload"), fmt_rate(self.snap.net_up as f64), "", MEM_COLOR);
                });
            });

            card(ui, tr("ПОДКЛЮЧЕНИЯ", "CONNECTIONS"), |ui| {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 6.0;
                    for (by_traffic, label) in [(false, tr("По имени", "By name")), (true, tr("По трафику", "By traffic"))] {
                        let sel = self.net_by_traffic == by_traffic;
                        let b = egui::Button::new(RichText::new(label).size(12.0).color(Color32::WHITE))
                            .fill(if sel { ACCENT } else { Color32::from_rgb(48, 48, 52) })
                            .corner_radius(CornerRadius::same(8));
                        if ui.add(b).clicked() {
                            self.net_by_traffic = by_traffic;
                        }
                    }
                });
                ui.add_space(6.0);
                let mut order: Vec<&NetIf> = self.snap.nets.iter().collect();
                if self.net_by_traffic {
                    order.sort_by(|a, b| (b.rx + b.tx).cmp(&(a.rx + a.tx)));
                }
                for n in order {
                    ui.horizontal(|ui| {
                        ui.label(RichText::new(&n.label).size(13.0).strong());
                        ui.label(RichText::new(&n.ips).size(11.0).color(TEXT_DIM));
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            ui.label(
                                RichText::new(format!("↓ {}   ↑ {}", fmt_rate(n.rx as f64), fmt_rate(n.tx as f64)))
                                    .size(12.0)
                                    .color(NET_COLOR),
                            );
                        });
                    });
                    ui.label(
                        RichText::new(format!("{} {} · {} {}", tr("всего принято", "total received"), fmt_bytes(n.total_rx as f64), tr("отправлено", "sent"), fmt_bytes(n.total_tx as f64)))
                            .size(11.0)
                            .color(TEXT_DIM),
                    );
                    ui.add_space(6.0);
                }
            });
        });
    }
}

fn side_item(
    ui: &mut egui::Ui,
    selected: bool,
    title: &str,
    sub: &str,
    color: Color32,
    hist: Option<(&VecDeque<f32>, f32)>,
) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 54.0), Sense::click());
    let p = ui.painter_at(rect);
    let bg = if selected {
        ACCENT.gamma_multiply(0.22)
    } else if resp.hovered() {
        Color32::from_rgb(46, 46, 50)
    } else {
        Color32::TRANSPARENT
    };
    p.rect_filled(rect, CornerRadius::same(10), bg);
    if selected {
        p.rect_filled(Rect::from_min_size(rect.min + Vec2::new(0.0, 12.0), Vec2::new(3.0, rect.height() - 24.0)), 2.0, ACCENT);
    }
    let text_clip = if hist.is_some() {
        Rect::from_min_max(rect.min, egui::pos2(rect.right() - 82.0, rect.bottom()))
    } else {
        rect
    };
    let tp = p.with_clip_rect(text_clip);
    tp.text(rect.left_top() + Vec2::new(14.0, 8.0), Align2::LEFT_TOP, title, FontId::proportional(14.0), Color32::WHITE);
    tp.text(rect.left_top() + Vec2::new(14.0, 29.0), Align2::LEFT_TOP, sub, FontId::proportional(11.0), TEXT_DIM);
    if let Some((h, max)) = hist {
        let r = Rect::from_min_size(rect.right_top() + Vec2::new(-76.0, 9.0), Vec2::new(64.0, 36.0));
        plot(&p, r, h, max, color, false);
    }
    resp.on_hover_cursor(egui::CursorIcon::PointingHand)
}

impl eframe::App for App {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        let mut latest = None;
        while let Ok(s) = self.rx.try_recv() {
            latest = Some(s);
        }
        if let Some(s) = latest {
            self.apply(s);
        }
        while let Ok((name, res)) = self.kill_rx.try_recv() {
            self.status = Some(match res {
                Ok(()) => (format!("{}: {name}", tr("Сигнал отправлен", "Signal sent")), true, Instant::now()),
                Err(e) if e == "cancel" => (tr("Отменено", "Cancelled").into(), false, Instant::now()),
                Err(_) => (format!("«{name}»: {}", tr("не удалось завершить", "could not terminate")), false, Instant::now()),
            });
        }
        ctx.request_repaint_after(Duration::from_secs(1));

        egui::Panel::left("tabs")
            .resizable(false)
            .exact_size(236.0)
            .frame(egui::Frame::new().fill(Color32::from_rgb(30, 30, 33)).inner_margin(Margin::symmetric(10, 12)))
            .show(ui, |ui| {
                ui.label(RichText::new(tr("Диспетчер задач", "Task Manager")).size(16.0).strong());
                ui.label(RichText::new(&self.stat.host).size(11.0).color(TEXT_DIM));
                ui.add_space(10.0);

                let mem = self.mem_hist.back().copied().unwrap_or(0.0);
                let disk_max = auto_max(&[&self.disk_hist], 1_048_576.0);
                let net_max = auto_max(&[&self.net_down_hist], 102_400.0);
                let items: [(Tab, &str, String, Color32, Option<(&VecDeque<f32>, f32)>); 6] = [
                    (Tab::Processes, tr("Процессы", "Processes"), format!("{} {}", self.snap.procs.len(), tr("шт.", "items")), APP_COLOR, None),
                    (Tab::Cpu, tr("ЦП", "CPU"), format!("{:.0}%", self.snap.cpu), CPU_COLOR, Some((&self.cpu_hist, 100.0))),
                    (
                        Tab::Memory,
                        tr("Память", "Memory"),
                        format!("{} ({mem:.0}%)", fmt_bytes(self.snap.used_mem as f64)),
                        MEM_COLOR,
                        Some((&self.mem_hist, 100.0)),
                    ),
                    (
                        Tab::Disk,
                        tr("Диск", "Disk"),
                        fmt_rate((self.snap.disk_read + self.snap.disk_write) as f64),
                        DISK_COLOR,
                        Some((&self.disk_hist, disk_max)),
                    ),
                    (
                        Tab::Network,
                        tr("Сеть", "Network"),
                        format!("↓{} ↑{}", fmt_bytes(self.snap.net_down as f64), fmt_bytes(self.snap.net_up as f64)),
                        NET_COLOR,
                        Some((&self.net_down_hist, net_max)),
                    ),
                    (
                        Tab::Gpu,
                        tr("Видеокарта", "GPU"),
                        self.snap.gpu_util.map_or(tr("н/д", "n/a").into(), |v| format!("{v:.0}%")),
                        GPU_COLOR,
                        Some((&self.gpu_hist, 100.0)),
                    ),
                ];
                let mut new_tab = None;
                for (tab, title, sub, color, hist) in items {
                    if side_item(ui, self.tab == tab, title, &sub, color, hist).clicked() {
                        new_tab = Some(tab);
                    }
                }
                if let Some(t) = new_tab {
                    self.tab = t;
                }
            });

        if self.tab == Tab::Processes {
            if let Some(p) = self.selected_proc() {
                egui::Panel::bottom("detail")
                    .resizable(false)
                    .frame(egui::Frame::new().inner_margin(Margin::symmetric(10, 4)))
                    .show(ui, |ui| self.detail_ui(ui, &p));
            }
        }

        egui::CentralPanel::default()
            .frame(egui::Frame::new().fill(Color32::from_rgb(28, 28, 30)).inner_margin(Margin::symmetric(14, 12)))
            .show(ui, |ui| match self.tab {
                Tab::Processes => self.processes_ui(ui),
                Tab::Cpu => self.cpu_ui(ui),
                Tab::Memory => self.memory_ui(ui),
                Tab::Disk => self.disk_ui(ui),
                Tab::Network => self.network_ui(ui),
                Tab::Gpu => self.gpu_ui(ui),
            });

        self.kill_dialog(&ctx);
    }
}

fn main() -> eframe::Result {
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([1200.0, 760.0])
            .with_min_inner_size([940.0, 580.0])
            .with_title(tr("Диспетчер задач", "Task Manager"))
            .with_icon(egui::IconData::default()),
        ..Default::default()
    };
    eframe::run_native(
        tr("Диспетчер задач", "Task Manager"),
        options,
        Box::new(|cc| {
            install_style(&cc.egui_ctx);
            Ok(Box::new(App::new(cc.egui_ctx.clone())))
        }),
    )
}
