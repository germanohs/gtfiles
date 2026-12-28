//! Detecção leve de topologia de armazenamento e sistema de arquivos no Linux.
//!
//! Consulta `statfs`, `/proc/self/fdinfo`, `/proc/self/mountinfo` e `/sys/dev/block` uma única vez
//! por operação de cópia (sem processos externos) para distinguir NVMe, SSD SATA, USB, HDD,
//! mesmo disco físico vs. discos distintos e subvolumes do mesmo Btrfs.
use std::ffi::CString;
use std::fs::{self, File};
use std::os::fd::{AsRawFd, FromRawFd};
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};

use super::storage_parsers::unescape_mount_path;

// Mágicas de sistemas de arquivos Linux ausentes em algumas versões da libc (`uapi/linux/magic.h`).
const BCACHEFS_SUPER_MAGIC: u32 = 0xca45_1a4e;
const CIFS_SUPER_MAGIC: u32 = 0xff53_4d42;
const SMB2_SUPER_MAGIC: u32 = 0xfe53_4d42;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum FsKind {
    Btrfs,
    Ext4,
    Xfs,
    F2fs,
    Bcachefs,
    Tmpfs,
    OtherLocal,
    NetworkOrFuse,
}

impl FsKind {
    pub(crate) fn is_local_disk(self) -> bool {
        matches!(
            self,
            Self::Btrfs | Self::Ext4 | Self::Xfs | Self::F2fs | Self::Bcachefs
        )
    }

    pub(crate) fn is_local(self) -> bool {
        self.is_local_disk() || matches!(self, Self::Tmpfs | Self::OtherLocal)
    }

    pub(crate) fn supports_reflink(self) -> bool {
        matches!(self, Self::Btrfs | Self::Xfs | Self::Bcachefs)
    }

    /// `fallocate(FALLOC_FL_KEEP_SIZE)` evita fragmentação no ext4/XFS/F2FS.
    /// No Btrfs é omitido para não desativar compressão transparente (ex.: `compress=zstd`).
    pub(crate) fn allows_fallocate(self) -> bool {
        matches!(self, Self::Ext4 | Self::Xfs | Self::F2fs)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum MediaKind {
    Nvme,
    Ssd,
    Usb,
    Hdd,
    Virtual,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct VolumeTopology {
    pub fs: FsKind,
    pub media: MediaKind,
    pub st_dev: u64,
    /// Dispositivo de montagem em `/proc/self/mountinfo` (igual entre subvolumes do mesmo Btrfs).
    pub mount_dev: Option<(u32, u32)>,
    /// Disco físico raiz (`major:minor` de `/sys/block/...`), resolvendo partições e dm-crypt/LVM.
    pub disk_id: Option<(u32, u32)>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct CopyTopology {
    pub src: VolumeTopology,
    pub dst: VolumeTopology,
    /// Mesmo sistema de arquivos (inclui subvolumes diferentes do mesmo volume Btrfs).
    pub same_fs: bool,
    /// Mesmo disco físico subjacente (compartilha barramento/IOPS).
    pub same_physical_disk: bool,
    /// `FICLONE` tem chance real de funcionar (mesmo volume Btrfs/XFS/bcachefs).
    pub reflink_possible: bool,
    /// `copy_file_range` não retornará `EXDEV` por cruzar sistemas de arquivos distintos.
    pub cfr_same_fs: bool,
}

impl CopyTopology {
    /// Sonda a topologia de origem e destino uma única vez antes de montar a fila de cópia.
    pub(crate) fn detect(src_path: &Path, dst_dir: &Path) -> Option<Self> {
        let mountinfo = fs::read_to_string("/proc/self/mountinfo").ok();
        let src = probe_volume(src_path, mountinfo.as_deref())?;
        let dst = probe_volume(dst_dir, mountinfo.as_deref())?;
        Some(Self::from_volumes(src, dst))
    }

    pub(crate) fn from_volumes(src: VolumeTopology, dst: VolumeTopology) -> Self {
        let same_fs = match (src.mount_dev, dst.mount_dev) {
            (Some(a), Some(b)) => a == b && src.fs == dst.fs,
            _ => src.st_dev == dst.st_dev && src.fs == dst.fs,
        };
        let same_physical_disk = match (src.disk_id, dst.disk_id) {
            (Some(a), Some(b)) => a == b,
            _ => same_fs,
        };
        let reflink_possible = same_fs && dst.fs.supports_reflink();
        let cfr_same_fs = same_fs;
        Self {
            src,
            dst,
            same_fs,
            same_physical_disk,
            reflink_possible,
            cfr_same_fs,
        }
    }

    pub(crate) fn is_rotational(&self) -> bool {
        self.src.media == MediaKind::Hdd || self.dst.media == MediaKind::Hdd
    }

    pub(crate) fn is_usb(&self) -> bool {
        self.src.media == MediaKind::Usb || self.dst.media == MediaKind::Usb
    }

    pub(crate) fn is_network(&self) -> bool {
        self.src.fs == FsKind::NetworkOrFuse || self.dst.fs == FsKind::NetworkOrFuse
    }

    /// Sistemas locais rápidos (NVMe, SSD ou tmpfs), sem disco mecânico, USB ou rede.
    pub(crate) fn is_local_fast(&self) -> bool {
        self.src.fs.is_local()
            && self.dst.fs.is_local()
            && !self.is_rotational()
            && !self.is_usb()
            && !self.is_network()
    }

    pub(crate) fn is_btrfs_dst(&self) -> bool {
        self.dst.fs == FsKind::Btrfs
    }

    pub(crate) fn is_btrfs_src(&self) -> bool {
        self.src.fs == FsKind::Btrfs
    }

    /// Arquivos gigantes isolados/dominantes vindos de origem não-Btrfs local (ext4/XFS/F2FS)
    /// saturam melhor o barramento PCIe/NVMe com faixas paralelas (`pread`/`pwrite`).
    /// Já leituras vindas de Btrfs rendem mais em fluxo sequencial com leitor auxiliar único.
    pub(crate) fn prefers_striped_huge_file(&self) -> bool {
        !self.reflink_possible
            && self.is_local_fast()
            && !self.is_btrfs_src()
            && self.src.fs.is_local_disk()
            && self.dst.fs.is_local_disk()
    }

    /// Em mesmo volume não-reflink (ex.: ext4 → ext4), `copy_file_range` copia em série sem
    /// paralelismo de leitura/escrita; para arquivos grandes, o pipeline/faixas dobra a taxa.
    pub(crate) fn bypass_same_fs_cfr_for_large(&self) -> bool {
        self.cfr_same_fs
            && !self.reflink_possible
            && self.is_local_fast()
            && self.src.fs.is_local_disk()
            && self.dst.fs.is_local_disk()
    }

    pub(crate) fn is_nvme_src(&self) -> bool {
        self.src.media == MediaKind::Nvme
    }
}

fn probe_volume(path: &Path, mountinfo: Option<&str>) -> Option<VolumeTopology> {
    let meta = fs::symlink_metadata(path).ok()?;
    let st_dev = meta.dev();
    let fs_magic = statfs_magic(path)?;
    let mut fs = classify_magic(fs_magic);
    let mut mount_dev = None;
    let mut mount_source: Option<String> = None;

    if let Some(info) = mountinfo
        && let Some(mnt_id) = path_mount_id(path)
        && let Some(entry) = parse_mountinfo_line(info, mnt_id)
    {
        mount_dev = entry.dev;
        if is_network_or_fuse_fstype(&entry.fs_type) {
            fs = FsKind::NetworkOrFuse;
        }
        mount_source = Some(entry.source);
    }

    let (disk_id, media) = resolve_media(fs, st_dev, mount_source.as_deref());
    Some(VolumeTopology {
        fs,
        media,
        st_dev,
        mount_dev,
        disk_id,
    })
}

fn statfs_magic(path: &Path) -> Option<u32> {
    let c = CString::new(path.as_os_str().as_bytes()).ok()?;
    // SAFETY: `statfs` contém apenas inteiros; zero é representação válida.
    let mut st: libc::statfs = unsafe { std::mem::zeroed() };
    // SAFETY: `c` termina em NUL e `st` tem o tamanho esperado pelo kernel.
    (unsafe { libc::statfs(c.as_ptr(), &mut st) } == 0).then_some(st.f_type as u32)
}

pub(crate) fn classify_magic(magic: u32) -> FsKind {
    match magic {
        m if m == libc::BTRFS_SUPER_MAGIC as u32 => FsKind::Btrfs,
        m if m == libc::EXT4_SUPER_MAGIC as u32 => FsKind::Ext4,
        m if m == libc::XFS_SUPER_MAGIC as u32 => FsKind::Xfs,
        m if m == libc::F2FS_SUPER_MAGIC as u32 => FsKind::F2fs,
        BCACHEFS_SUPER_MAGIC => FsKind::Bcachefs,
        m if m == libc::TMPFS_MAGIC as u32 => FsKind::Tmpfs,
        m if m == libc::NFS_SUPER_MAGIC as u32
            || m == CIFS_SUPER_MAGIC
            || m == libc::SMB_SUPER_MAGIC as u32
            || m == SMB2_SUPER_MAGIC
            || m == libc::FUSE_SUPER_MAGIC as u32 =>
        {
            FsKind::NetworkOrFuse
        }
        _ => FsKind::OtherLocal,
    }
}

fn is_network_or_fuse_fstype(fs_type: &str) -> bool {
    fs_type.starts_with("fuse.")
        || matches!(
            fs_type,
            "fuse" | "cifs" | "smb3" | "nfs" | "nfs4" | "9p" | "ceph" | "glusterfs"
        )
}

fn path_mount_id(path: &Path) -> Option<u64> {
    let c = CString::new(path.as_os_str().as_bytes()).ok()?;
    // SAFETY: `c` termina em NUL; `O_PATH | O_CLOEXEC` abre somente metadados sem bloqueio.
    let fd = unsafe { libc::open(c.as_ptr(), libc::O_PATH | libc::O_CLOEXEC) };
    if fd < 0 {
        return None;
    }
    // SAFETY: descritor recém-aberto passa a pertencer a `File` e é fechado no drop.
    let file = unsafe { File::from_raw_fd(fd) };
    let info = fs::read_to_string(format!("/proc/self/fdinfo/{}", file.as_raw_fd())).ok()?;
    info.lines()
        .find_map(|line| line.strip_prefix("mnt_id:"))?
        .trim()
        .parse()
        .ok()
}

struct MountInfoEntry {
    dev: Option<(u32, u32)>,
    fs_type: String,
    source: String,
}

fn parse_mountinfo_line(mountinfo: &str, wanted_id: u64) -> Option<MountInfoEntry> {
    let id_str = wanted_id.to_string();
    for line in mountinfo.lines() {
        let mut fields = line.split_ascii_whitespace();
        if fields.next() != Some(id_str.as_str()) {
            continue;
        }
        let _parent_id = fields.next()?;
        let dev = parse_major_minor(fields.next()?);
        let (_, tail) = line.split_once(" - ")?;
        let mut after = tail.split_ascii_whitespace();
        let fs_type = after.next()?.to_owned();
        let source = unescape_mount_path(after.next()?);
        return Some(MountInfoEntry {
            dev,
            fs_type,
            source,
        });
    }
    None
}

fn parse_major_minor(text: &str) -> Option<(u32, u32)> {
    let (maj, min) = text.trim().split_once(':')?;
    Some((maj.parse().ok()?, min.parse().ok()?))
}

fn resolve_media(
    fs: FsKind,
    st_dev: u64,
    mount_source: Option<&str>,
) -> (Option<(u32, u32)>, MediaKind) {
    if fs == FsKind::Tmpfs || fs == FsKind::NetworkOrFuse {
        return (None, MediaKind::Virtual);
    }
    let block_maj_min = mount_source
        .filter(|src| src.starts_with("/dev/"))
        .and_then(|src| fs::metadata(src).ok())
        .map(|m| {
            let rdev = m.rdev();
            (libc::major(rdev), libc::minor(rdev))
        })
        .filter(|&(maj, _)| maj != 0)
        .or_else(|| {
            let maj = libc::major(st_dev);
            let min = libc::minor(st_dev);
            (maj != 0).then_some((maj, min))
        });

    let Some((maj, min)) = block_maj_min else {
        return (None, MediaKind::Virtual);
    };
    resolve_sysfs_block(maj, min)
}

fn resolve_sysfs_block(maj: u32, min: u32) -> (Option<(u32, u32)>, MediaKind) {
    let Some(disk_path) =
        walk_to_physical_disk(PathBuf::from(format!("/sys/dev/block/{maj}:{min}")), 0)
    else {
        return (Some((maj, min)), MediaKind::Ssd);
    };
    let disk_id = fs::read_to_string(disk_path.join("dev"))
        .ok()
        .and_then(|s| parse_major_minor(&s))
        .or(Some((maj, min)));
    let rotational = fs::read_to_string(disk_path.join("queue/rotational"))
        .ok()
        .is_some_and(|s| s.trim() == "1");
    let removable = fs::read_to_string(disk_path.join("removable"))
        .ok()
        .is_some_and(|s| s.trim() == "1");
    let canonical = disk_path.to_string_lossy();
    let media = classify_sysfs_media(&canonical, rotational, removable);
    (disk_id, media)
}

fn walk_to_physical_disk(path: PathBuf, depth: u8) -> Option<PathBuf> {
    if depth >= 4 {
        return None;
    }
    let mut cur = fs::canonicalize(path).ok()?;
    // Partição → diretório pai no sysfs é o disco inteiro (ex.: .../nvme0n1/nvme0n1p1 → .../nvme0n1).
    if cur.join("partition").exists()
        && let Some(parent) = cur.parent()
    {
        cur = parent.to_path_buf();
    }
    // Dispositivos empilhados (dm-crypt/LUKS, LVM, mdraid): siga o primeiro escravo.
    let slaves = cur.join("slaves");
    if let Ok(mut entries) = fs::read_dir(&slaves)
        && let Some(Ok(first)) = entries.next()
        && let Some(underlying) = walk_to_physical_disk(first.path(), depth + 1)
    {
        return Some(underlying);
    }
    Some(cur)
}

fn classify_sysfs_media(
    canonical_sysfs_path: &str,
    rotational: bool,
    removable: bool,
) -> MediaKind {
    if canonical_sysfs_path.contains("/usb") || removable {
        return MediaKind::Usb;
    }
    if rotational {
        return MediaKind::Hdd;
    }
    if canonical_sysfs_path.contains("/nvme") {
        return MediaKind::Nvme;
    }
    MediaKind::Ssd
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mountinfo_parser_extracts_same_dev_for_btrfs_subvolumes() {
        let info = concat!(
            "59 42 0:35 /@home /home rw,noatime - btrfs /dev/nvme0n1p2 rw,compress=zstd:1\n",
            "221 42 0:35 /@tmp /var/tmp rw,noatime - btrfs /dev/nvme0n1p2 rw,compress=zstd:1\n",
            "54 42 259:2 / /mnt/KC3000 rw,noatime - ext4 /dev/nvme1n1p1 rw\n",
            "99 42 0:60 / /run/kio\\040dir rw - fuse.kio-fuse kio-fuse rw\n",
        );
        let home = parse_mountinfo_line(info, 59).unwrap();
        let tmp = parse_mountinfo_line(info, 221).unwrap();
        let ext4 = parse_mountinfo_line(info, 54).unwrap();
        let kio = parse_mountinfo_line(info, 99).unwrap();
        assert_eq!(home.dev, Some((0, 35)));
        assert_eq!(tmp.dev, Some((0, 35)));
        assert_eq!(home.source, "/dev/nvme0n1p2");
        assert_eq!(ext4.fs_type, "ext4");
        assert_eq!(ext4.source, "/dev/nvme1n1p1");
        assert!(is_network_or_fuse_fstype(&kio.fs_type));
    }

    #[test]
    fn sysfs_media_classification_distinguishes_nvme_ssd_hdd_and_usb() {
        assert_eq!(
            classify_sysfs_media(
                "/sys/devices/pci0000:00/0000:02:00.0/nvme/nvme0/nvme0n1",
                false,
                false
            ),
            MediaKind::Nvme
        );
        assert_eq!(
            classify_sysfs_media(
                "/sys/devices/pci0000:00/ata1/host0/target0:0:0/block/sda",
                false,
                false
            ),
            MediaKind::Ssd
        );
        assert_eq!(
            classify_sysfs_media(
                "/sys/devices/pci0000:00/ata1/host0/target0:0:0/block/sdb",
                true,
                false
            ),
            MediaKind::Hdd
        );
        assert_eq!(
            classify_sysfs_media(
                "/sys/devices/pci0000:00/usb2/2-1/host4/block/sdc",
                false,
                true
            ),
            MediaKind::Usb
        );
    }

    #[test]
    fn topology_flags_capture_same_fs_btrfs_subvolumes_and_cross_nvme() {
        let btrfs_a = VolumeTopology {
            fs: FsKind::Btrfs,
            media: MediaKind::Nvme,
            st_dev: 53,
            mount_dev: Some((0, 35)),
            disk_id: Some((259, 0)),
        };
        let btrfs_b = VolumeTopology {
            st_dev: 58,
            ..btrfs_a
        };
        let ext4 = VolumeTopology {
            fs: FsKind::Ext4,
            media: MediaKind::Nvme,
            st_dev: 66306,
            mount_dev: Some((259, 2)),
            disk_id: Some((259, 1)),
        };

        let same_btrfs = CopyTopology::from_volumes(btrfs_a, btrfs_b);
        assert!(same_btrfs.same_fs);
        assert!(same_btrfs.same_physical_disk);
        assert!(same_btrfs.reflink_possible);
        assert!(!same_btrfs.prefers_striped_huge_file());

        let ext4_to_btrfs = CopyTopology::from_volumes(ext4, btrfs_a);
        assert!(!ext4_to_btrfs.same_fs);
        assert!(!ext4_to_btrfs.same_physical_disk);
        assert!(!ext4_to_btrfs.reflink_possible);
        assert!(ext4_to_btrfs.prefers_striped_huge_file());
        assert!(!ext4_to_btrfs.dst.fs.allows_fallocate());

        let btrfs_to_ext4 = CopyTopology::from_volumes(btrfs_a, ext4);
        assert!(!btrfs_to_ext4.prefers_striped_huge_file());
        assert!(btrfs_to_ext4.dst.fs.allows_fallocate());

        let same_ext4 = CopyTopology::from_volumes(ext4, ext4);
        assert!(same_ext4.same_fs);
        assert!(same_ext4.same_physical_disk);
        assert!(!same_ext4.reflink_possible);
        assert!(same_ext4.bypass_same_fs_cfr_for_large());
        assert!(same_ext4.prefers_striped_huge_file());
    }
}
