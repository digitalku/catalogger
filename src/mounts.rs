//! Which disk a folder is on, and where a cataloged disk is mounted now.
//!
//! A disk is known by its filesystem UUID, read from `/dev/disk/by-uuid` or,
//! inside the Flatpak sandbox where `/dev/disk` is hidden, from UDisks2 over
//! the system bus. A disk is matched to a mount through its device number or
//! device path in `/proc/self/mountinfo`. Network and FUSE mounts have no
//! UUID and are known by their type and source instead (`cifs://nas/share`).

use gtk::gio;
use gtk::glib;
use gtk::prelude::*;
use std::collections::HashMap;
use std::fs;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};

#[derive(Clone, Debug)]
pub struct Mount {
    pub major: u32,
    pub minor: u32,
    /// The folder of the filesystem this mount shows (`/` unless a bind mount).
    pub root: String,
    pub mount_point: PathBuf,
    pub fstype: String,
    pub source: String,
}

impl Mount {
    pub fn devnum(&self) -> u64 {
        makedev(self.major, self.minor)
    }
}

fn makedev(major: u32, minor: u32) -> u64 {
    let (major, minor) = (major as u64, minor as u64);
    ((major & 0xffff_f000) << 32) | ((major & 0xfff) << 8) | ((minor & 0xffff_ff00) << 12) | (minor & 0xff)
}

fn unescape(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'\\' && i + 3 < b.len() && b[i + 1..i + 4].iter().all(|c| (b'0'..=b'7').contains(c)) {
            let v = (b[i + 1] - b'0') * 64 + (b[i + 2] - b'0') * 8 + (b[i + 3] - b'0');
            out.push(v);
            i += 4;
        } else {
            out.push(b[i]);
            i += 1;
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

pub fn read_mountinfo() -> String {
    fs::read_to_string("/proc/self/mountinfo").unwrap_or_default()
}

pub fn parse_mountinfo(raw: &str) -> Vec<Mount> {
    raw.lines()
        .filter_map(|line| {
            let (left, right) = line.split_once(" - ")?;
            let l: Vec<&str> = left.split(' ').collect();
            let r: Vec<&str> = right.split(' ').collect();
            if l.len() < 5 || r.len() < 2 {
                return None;
            }
            let (maj, min) = l[2].split_once(':')?;
            Some(Mount {
                major: maj.parse().ok()?,
                minor: min.parse().ok()?,
                root: unescape(l[3]),
                mount_point: PathBuf::from(unescape(l[4])),
                fstype: r[0].to_string(),
                source: unescape(r[1]),
            })
        })
        .collect()
}

/// The mount `path` is on: the longest mount point above it (the last one
/// mounted when several share it).
pub fn mount_for<'a>(mounts: &'a [Mount], path: &Path) -> Option<&'a Mount> {
    let mut best: Option<&Mount> = None;
    for m in mounts {
        if path.starts_with(&m.mount_point)
            && best.is_none_or(|b| m.mount_point.as_os_str().len() >= b.mount_point.as_os_str().len())
        {
            best = Some(m);
        }
    }
    best
}

#[derive(Clone, Debug, Default)]
pub struct FsInfo {
    pub uuid: Option<String>,
    pub label: Option<String>,
    pub fstype: String,
    pub size: i64,
}

#[derive(Clone, Debug)]
pub struct BlockDevice {
    pub device: String,
    pub devnum: u64,
    pub uuid: Option<String>,
    pub label: Option<String>,
    pub fstype: Option<String>,
    pub size: i64,
}

fn nonempty(s: Option<String>) -> Option<String> {
    s.filter(|s| !s.is_empty())
}

/// Block devices with a filesystem, from UDisks2. Empty when it is not there.
pub fn udisks_blocks() -> Vec<BlockDevice> {
    let Ok(conn) = gio::bus_get_sync(gio::BusType::System, None::<&gio::Cancellable>) else {
        return Vec::new();
    };
    let Ok(reply) = conn.call_sync(
        Some("org.freedesktop.UDisks2"),
        "/org/freedesktop/UDisks2",
        "org.freedesktop.DBus.ObjectManager",
        "GetManagedObjects",
        None,
        glib::VariantTy::new("(a{oa{sa{sv}}})").ok(),
        gio::DBusCallFlags::NONE,
        3000,
        None::<&gio::Cancellable>,
    ) else {
        return Vec::new();
    };
    let objects = reply.child_value(0);
    let mut out = Vec::new();
    for i in 0..objects.n_children() {
        let entry = objects.child_value(i);
        let ifaces = entry.child_value(1);
        let Some(block) = dict_get(&ifaces, "org.freedesktop.UDisks2.Block") else {
            continue;
        };
        let get_str = |k: &str| dict_get(&block, k).and_then(|v| v.str().map(str::to_string));
        let device = dict_get(&block, "Device")
            .and_then(|v| v.fixed_array::<u8>().ok().map(|b| b.to_vec()))
            .map(|b| String::from_utf8_lossy(b.split(|c| *c == 0).next().unwrap_or(&[])).into_owned())
            .unwrap_or_default();
        out.push(BlockDevice {
            device,
            devnum: dict_get(&block, "DeviceNumber").and_then(|v| v.get::<u64>()).unwrap_or(0),
            uuid: nonempty(get_str("IdUUID")),
            label: nonempty(get_str("IdLabel")),
            fstype: nonempty(get_str("IdType")),
            size: dict_get(&block, "Size").and_then(|v| v.get::<u64>()).unwrap_or(0) as i64,
        });
    }
    out
}

/// The value under `key` in a D-Bus dictionary (`a{s*}`), unboxed from `v`.
fn dict_get(dict: &glib::Variant, key: &str) -> Option<glib::Variant> {
    (0..dict.n_children()).find_map(|i| {
        let e = dict.child_value(i);
        if e.child_value(0).str() != Some(key) {
            return None;
        }
        let v = e.child_value(1);
        Some(v.as_variant().unwrap_or(v))
    })
}

fn decode_udev(s: &str) -> String {
    // /dev/disk/by-label escapes as \x20.
    let mut out = String::new();
    let mut rest = s;
    while let Some(i) = rest.find("\\x") {
        out.push_str(&rest[..i]);
        let hex = rest.get(i + 2..i + 4).and_then(|h| u8::from_str_radix(h, 16).ok());
        match hex {
            Some(c) => {
                out.push(c as char);
                rest = &rest[i + 4..];
            }
            None => {
                out.push_str("\\x");
                rest = &rest[i + 2..];
            }
        }
    }
    out.push_str(rest);
    out
}

/// `(name, device number)` for each link in a `/dev/disk/by-*` folder.
fn dev_links(dir: &str) -> Vec<(String, u64)> {
    let Ok(rd) = fs::read_dir(dir) else { return Vec::new() };
    rd.flatten()
        .filter_map(|e| {
            let md = fs::metadata(e.path()).ok()?;
            Some((decode_udev(&e.file_name().to_string_lossy()), md.rdev()))
        })
        .collect()
}

/// What is known about the filesystems behind the mounts, gathered once.
pub struct Probe {
    pub mounts: Vec<Mount>,
    blocks: Vec<BlockDevice>,
    by_uuid: Vec<(String, u64)>,
    by_label: Vec<(String, u64)>,
    statvfs: HashMap<PathBuf, i64>,
}

const NETWORK_FS: &[&str] = &["cifs", "smb3", "nfs", "nfs4", "sshfs", "fuse.sshfs", "fuse.rclone", "9p", "davfs"];

impl Probe {
    pub fn new(raw_mountinfo: &str) -> Self {
        let by_uuid = dev_links("/dev/disk/by-uuid");
        let blocks = if by_uuid.is_empty() { udisks_blocks() } else { Vec::new() };
        Self {
            mounts: parse_mountinfo(raw_mountinfo),
            blocks,
            by_uuid,
            by_label: dev_links("/dev/disk/by-label"),
            statvfs: HashMap::new(),
        }
    }

    pub fn fs_info(&mut self, m: &Mount) -> FsInfo {
        let devnum = m.devnum();
        let source_rdev = fs::metadata(&m.source).ok().map(|md| md.rdev()).filter(|r| *r != 0);
        let matches = |n: u64| n == devnum || Some(n) == source_rdev;
        let mut info = FsInfo { fstype: m.fstype.clone(), ..Default::default() };
        if let Some((u, _)) = self.by_uuid.iter().find(|(_, n)| matches(*n)) {
            info.uuid = Some(u.clone());
            info.label = self.by_label.iter().find(|(_, n)| matches(*n)).map(|(l, _)| l.clone());
        } else if let Some(b) = self.blocks.iter().find(|b| matches(b.devnum) || (!b.device.is_empty() && b.device == m.source)) {
            info.uuid = b.uuid.clone();
            info.label = b.label.clone();
            if let Some(t) = &b.fstype {
                info.fstype = t.clone();
            }
            info.size = b.size;
        }
        if info.uuid.is_none() && (NETWORK_FS.contains(&m.fstype.as_str()) || m.fstype.starts_with("fuse")) {
            info.uuid = Some(format!("{}://{}", m.fstype, m.source.trim_start_matches('/')));
        }
        if info.size == 0 {
            info.size = *self
                .statvfs
                .entry(m.mount_point.clone())
                .or_insert_with(|| capacity(&m.mount_point));
        }
        info
    }

    /// Where a cataloged disk is now, if it is attached.
    pub fn locate(&mut self, fs_uuid: Option<&str>, root_rel: &str, last_path: &str) -> Option<PathBuf> {
        let Some(uuid) = fs_uuid else {
            let p = PathBuf::from(last_path);
            return p.is_dir().then_some(p);
        };
        let last = Path::new(last_path);
        // The mount the disk was last seen at goes first: several bind mounts
        // of one filesystem may be visible, the sandbox's included.
        let mut mounts = self.mounts.clone();
        mounts.sort_by_key(|m| !last.starts_with(&m.mount_point));
        for m in &mounts {
            if self.fs_info(m).uuid.as_deref() != Some(uuid) {
                continue;
            }
            let Ok(suffix) = Path::new(root_rel).strip_prefix(&m.root) else { continue };
            let candidate = m.mount_point.join(suffix);
            if candidate.is_dir() {
                return Some(candidate);
            }
        }
        None
    }
}

fn capacity(path: &Path) -> i64 {
    let Ok(info) = gio::File::for_path(path).query_filesystem_info("filesystem::size", None::<&gio::Cancellable>) else {
        return 0;
    };
    info.attribute_uint64("filesystem::size") as i64
}

/// A folder chosen to be cataloged, and the disk it is on.
#[derive(Clone, Debug)]
pub struct Identified {
    pub path: PathBuf,
    pub mount_point: PathBuf,
    pub root_rel: String,
    pub info: FsInfo,
}

pub fn identify(path: &Path) -> Result<Identified, String> {
    let path = fs::canonicalize(path).map_err(|e| format!("{}: {e}", path.display()))?;
    if !path.is_dir() {
        return Err(format!("{} is not a folder", path.display()));
    }
    let mut probe = Probe::new(&read_mountinfo());
    let m = mount_for(&probe.mounts, &path).cloned().ok_or("Could not find the disk this folder is on")?;
    let suffix = path.strip_prefix(&m.mount_point).unwrap_or(Path::new(""));
    let root_rel = Path::new(&m.root).join(suffix).to_string_lossy().into_owned();
    let info = probe.fs_info(&m);
    Ok(Identified { path, mount_point: m.mount_point.clone(), root_rel, info })
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = "\
29 1 259:2 / / rw,relatime shared:1 - ext4 /dev/nvme0n1p2 rw
120 29 8:17 / /media/orion/My\\040Disk rw,nosuid shared:60 - exfat /dev/sdb1 rw
121 29 8:17 /Photos /srv/photos rw shared:60 - exfat /dev/sdb1 rw
122 29 0:55 / /mnt/nas rw - cifs //nas/share rw
";

    #[test]
    fn parse_and_lookup() {
        let mounts = parse_mountinfo(SAMPLE);
        assert_eq!(mounts.len(), 4);
        assert_eq!(mounts[1].mount_point, PathBuf::from("/media/orion/My Disk"));
        assert_eq!(mounts[2].root, "/Photos");
        let m = mount_for(&mounts, Path::new("/media/orion/My Disk/a/b")).unwrap();
        assert_eq!(m.source, "/dev/sdb1");
        assert_eq!(mount_for(&mounts, Path::new("/home/x")).unwrap().mount_point, PathBuf::from("/"));
        assert_eq!(makedev(8, 17), 2065);
        assert_eq!(decode_udev("My\\x20Disk"), "My Disk");
    }

    #[test]
    fn network_identity() {
        let mut probe = Probe {
            mounts: parse_mountinfo(SAMPLE),
            blocks: Vec::new(),
            by_uuid: Vec::new(),
            by_label: Vec::new(),
            statvfs: HashMap::new(),
        };
        let nas = probe.mounts[3].clone();
        probe.statvfs.insert(nas.mount_point.clone(), 1);
        assert_eq!(probe.fs_info(&nas).uuid.as_deref(), Some("cifs://nas/share"));
    }
}
