//! Discos e volumes do sistema.
#[cfg(unix)]
use std::path::Path;
#[cfg(target_os = "linux")]
use std::path::PathBuf;

#[cfg(target_os = "linux")]
use gt_files::platform::linux::storage_parsers::{
    parse_lsblk_json, parse_udisks_mount_output, parse_udisks_unlock_output,
};
use gt_files::platform::storage::{list_storage_volumes, storage_state_signature};

#[test]
fn storage_lists_system_root() {
    let live = list_storage_volumes();
    assert!(!live.is_empty());
    assert!(live[0].is_system_root);
    #[cfg(unix)]
    assert_eq!(live[0].mount_point.as_deref(), Some(Path::new("/")));
    assert_eq!(storage_state_signature(), storage_state_signature());
}

#[cfg(target_os = "linux")]
#[test]
fn secondary_usb_and_encrypted_volumes_are_listed() {
    // Realistic multi-disk Linux lsblk JSON:
    // - zram0 swap (skip)
    // - nvme1n1: system disk with GPT ESP (/boot) + Btrfs root with subvolumes (skip)
    // - nvme0n1: secondary internal NVMe with 1 mounted ext4 + 1 unmounted ext4 + 1 unmounted NTFS
    // - nvme2n1: hotplug USB/NVMe enclosure with unmounted Ventoy NTFS + VTOYEFI + VentoyDados NTFS
    // - sda: USB pendrive with locked LUKS partition
    let sample = r#"{
      "blockdevices": [
        {
          "name": "zram0", "path": "/dev/zram0", "fstype": "swap", "size": 17179869184,
          "mountpoint": "[SWAP]", "mountpoints": ["[SWAP]"], "rm": false, "hotplug": false, "type": "disk"
        },
        {
          "name": "nvme1n1", "path": "/dev/nvme1n1", "size": 1000204886016, "rm": false, "hotplug": false, "tran": "nvme", "type": "disk",
          "children": [
            {
              "name": "nvme1n1p1", "path": "/dev/nvme1n1p1", "pkname": "nvme1n1", "fstype": "vfat",
              "parttype": "c12a7328-f81f-11d2-ba4b-00a0c93ec93b", "size": 2147483648,
              "mountpoint": "/boot", "mountpoints": ["/boot"], "rm": false, "hotplug": false, "type": "part"
            },
            {
              "name": "nvme1n1p2", "path": "/dev/nvme1n1p2", "pkname": "nvme1n1", "fstype": "btrfs",
              "size": 998055297024, "mountpoint": "/var/log",
              "mountpoints": ["/var/log", "/home", "/"], "rm": false, "hotplug": false, "type": "part"
            }
          ]
        },
        {
          "name": "nvme0n1", "path": "/dev/nvme0n1", "size": 1000204886016, "rm": false, "hotplug": false, "tran": "nvme", "type": "disk",
          "children": [
            {
              "name": "nvme0n1p1", "path": "/dev/nvme0n1p1", "pkname": "nvme0n1", "label": "win2025",
              "fstype": "ext4", "size": 500000000000, "mountpoint": "/run/media/user/win2025",
              "mountpoints": ["/run/media/user/win2025"], "rm": false, "hotplug": false, "type": "part"
            },
            {
              "name": "nvme0n1p2", "path": "/dev/nvme0n1p2", "pkname": "nvme0n1", "label": "vmlinux",
              "fstype": "ext4", "size": 107374182400, "mountpoint": null, "mountpoints": [null],
              "rm": false, "hotplug": false, "type": "part"
            },
            {
              "name": "nvme0n1p3", "path": "/dev/nvme0n1p3", "pkname": "nvme0n1", "label": "bkKC3000",
              "fstype": "ntfs", "size": 394492739584, "mountpoint": null, "mountpoints": [null],
              "rm": false, "hotplug": false, "type": "part"
            }
          ]
        },
        {
          "name": "nvme2n1", "path": "/dev/nvme2n1", "size": 1000204886016, "rm": false, "hotplug": true, "tran": "usb", "type": "disk",
          "children": [
            {
              "name": "nvme2n1p1", "path": "/dev/nvme2n1p1", "pkname": "nvme2n1", "label": "Ventoy",
              "fstype": "ntfs", "size": 194884124672, "mountpoint": null, "mountpoints": [null],
              "rm": false, "hotplug": true, "type": "part"
            },
            {
              "name": "nvme2n1p2", "path": "/dev/nvme2n1p2", "pkname": "nvme2n1", "label": "VTOYEFI",
              "fstype": "vfat", "parttype": "c12a7328-f81f-11d2-ba4b-00a0c93ec93b", "size": 33554432,
              "mountpoint": null, "mountpoints": [null], "rm": false, "hotplug": true, "type": "part"
            },
            {
              "name": "nvme2n1p3", "path": "/dev/nvme2n1p3", "pkname": "nvme2n1", "label": "VentoyDados",
              "fstype": "ntfs", "size": 805285224448, "mountpoint": null, "mountpoints": [null],
              "rm": false, "hotplug": true, "type": "part"
            }
          ]
        },
        {
          "name": "sda", "path": "/dev/sda", "size": 64000000000, "rm": true, "hotplug": true, "tran": "usb", "type": "disk",
          "children": [
            {
              "name": "sda1", "path": "/dev/sda1", "pkname": "sda", "label": "CofreUSB",
              "fstype": "crypto_LUKS", "size": 63999000000, "mountpoint": null, "mountpoints": [null],
              "rm": true, "hotplug": true, "type": "part"
            }
          ]
        }
      ]
    }"#;

    let vols = parse_lsblk_json(sample);
    let labels: Vec<&str> = vols.iter().map(|v| v.short_label.as_str()).collect();
    assert_eq!(
        labels,
        vec![
            "win2025",
            "vmlinux",
            "bkKC3000",
            "Ventoy",
            "VentoyDados",
            "CofreUSB"
        ]
    );

    // Secondary internal disk partitions
    let win2025 = vols.iter().find(|v| v.short_label == "win2025").unwrap();
    assert!(win2025.is_mounted());
    assert!(!win2025.is_removable);
    assert_eq!(
        win2025.parent_disk.as_deref(),
        Some(Path::new("/dev/nvme0n1"))
    );

    let vmlinux = vols.iter().find(|v| v.short_label == "vmlinux").unwrap();
    assert!(!vmlinux.is_mounted());
    assert!(!vmlinux.is_removable);
    assert_eq!(vmlinux.display_name, "vmlinux · 100,00 GB");
    assert!(vmlinux.tooltip.contains("Não montado"));

    // Hotplug USB enclosure partitions inherit removable flag & parent disk
    let ventoy = vols.iter().find(|v| v.short_label == "Ventoy").unwrap();
    assert!(ventoy.is_removable);
    assert!(!ventoy.is_mounted());
    assert_eq!(
        ventoy.parent_disk.as_deref(),
        Some(Path::new("/dev/nvme2n1"))
    );

    // LUKS encrypted USB partition
    let luks = vols.iter().find(|v| v.short_label == "CofreUSB").unwrap();
    assert!(luks.is_encrypted);
    assert!(luks.is_removable);
    assert!(!luks.is_mounted());
    assert!(luks.display_name.contains("(LUKS)"));
}

#[cfg(target_os = "linux")]
#[test]
fn udisks_answers_are_read_in_english_and_portuguese() {
    assert_eq!(
        parse_udisks_mount_output("Mounted /dev/nvme0n1p2 at /run/media/germano/vmlinux.\n"),
        Some(PathBuf::from("/run/media/germano/vmlinux"))
    );
    assert_eq!(
        parse_udisks_mount_output("Montado /dev/sdb1 em /run/media/germano/Meu Pendrive USB."),
        Some(PathBuf::from("/run/media/germano/Meu Pendrive USB"))
    );
    assert_eq!(
        parse_udisks_unlock_output("Unlocked /dev/sda1 as /dev/dm-0.\n"),
        Some(PathBuf::from("/dev/dm-0"))
    );
}
