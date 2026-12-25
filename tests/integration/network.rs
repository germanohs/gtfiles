//! Endereços de rede, conexões guardadas e descoberta de servidores.
use std::fs;
use tempfile::TempDir;

use gt_files::core::network_models::{
    MountedNetworkShare, NetworkBookmark, NetworkConnectRequest, NetworkProtocol,
    NetworkUnmountKind, mounted_share_matches_bookmark, parse_network_uri, split_host_port,
    validate_credential_value,
};
use gt_files::core::settings::ExplorerSettings;
#[cfg(target_os = "linux")]
use gt_files::platform::linux::network_parsers::{parse_avahi_output, parse_smbclient_shares};
use gt_files::platform::network::disconnect_network_share;

#[test]
fn ipv6_host_and_port_are_told_apart() {
    let ipv6_req = NetworkConnectRequest {
        protocol: NetworkProtocol::Smb,
        host: "fd00::10".to_string(),
        port: None,
        share_or_path: "Publico".to_string(),
        username: None,
        password: None,
        domain: None,
        prefer_kernel_cifs: false,
    };
    assert_eq!(ipv6_req.build_uri(false), "smb://[fd00::10]/Publico");
    assert_eq!(ipv6_req.display_label(), "fd00::10/Publico (SMB)");

    assert_eq!(
        split_host_port("192.168.1.10:4450", None),
        ("192.168.1.10".to_string(), Some(4450))
    );
    assert_eq!(
        split_host_port("[fd00::10]:2222", None),
        ("fd00::10".to_string(), Some(2222))
    );
    assert_eq!(
        split_host_port("fd00::10", None),
        ("fd00::10".to_string(), None)
    );
}

#[test]
fn port_survives_the_round_trip() {
    let sftp_port = parse_network_uri("sftp://admin@10.0.0.5:2222/srv/dados").unwrap();
    assert_eq!(sftp_port.protocol, NetworkProtocol::Sftp);
    assert_eq!(sftp_port.host, "10.0.0.5");
    assert_eq!(sftp_port.port, Some(2222));
    assert_eq!(sftp_port.share_or_path, "/srv/dados");
    assert_eq!(
        sftp_port.build_uri(false),
        "sftp://admin@10.0.0.5:2222/srv/dados"
    );

    let ipv6_port = parse_network_uri("sftp://admin@[fd00::10]:2222/srv").unwrap();
    assert_eq!(ipv6_port.host, "fd00::10");
    assert_eq!(ipv6_port.port, Some(2222));
    assert_eq!(
        ipv6_port.build_uri(false),
        "sftp://admin@[fd00::10]:2222/srv"
    );
}

#[test]
fn windows_share_paths_are_accepted() {
    let unc = parse_network_uri(r"\\192.168.1.10\Documentos\2026").unwrap();
    assert_eq!(unc.protocol, NetworkProtocol::Smb);
    assert_eq!(unc.host, "192.168.1.10");
    assert_eq!(unc.port, None);
    assert_eq!(unc.share_or_path, "Documentos/2026");

    let unc_host_only = parse_network_uri(r"\\SERVIDOR").unwrap();
    assert_eq!(unc_host_only.protocol, NetworkProtocol::Smb);
    assert_eq!(unc_host_only.host, "SERVIDOR");
    assert!(unc_host_only.share_or_path.is_empty());
}

#[test]
fn smb_address_carries_domain_user_and_encoded_folder() {
    let smb = parse_network_uri("smb://EMPRESA;joao:segredo@nas.local/Meus%20Documentos").unwrap();
    assert_eq!(smb.protocol, NetworkProtocol::Smb);
    assert_eq!(smb.domain.as_deref(), Some("EMPRESA"));
    assert_eq!(smb.username.as_deref(), Some("joao"));
    assert_eq!(smb.password.as_deref(), Some("segredo"));
    assert_eq!(smb.host, "nas.local");
    assert_eq!(smb.share_or_path, "Meus Documentos");
    assert_eq!(
        smb.build_uri(false),
        "smb://EMPRESA;joao@nas.local/Meus%20Documentos"
    );
    assert_eq!(
        smb.build_uri(true),
        "smb://EMPRESA;joao:segredo@nas.local/Meus%20Documentos"
    );
}

#[test]
fn sftp_nfs_and_webdav_keep_the_absolute_path() {
    let sftp = parse_network_uri("sftp://admin@10.0.0.5/srv/dados").unwrap();
    assert_eq!(sftp.protocol, NetworkProtocol::Sftp);
    assert_eq!(sftp.username.as_deref(), Some("admin"));
    assert_eq!(sftp.host, "10.0.0.5");
    assert_eq!(sftp.share_or_path, "/srv/dados");
    assert_eq!(sftp.build_uri(false), "sftp://admin@10.0.0.5/srv/dados");

    let nfs = parse_network_uri("nfs://192.168.1.50/export/backup").unwrap();
    assert_eq!(nfs.protocol, NetworkProtocol::Nfs);
    assert_eq!(nfs.share_or_path, "/export/backup");

    let davs = parse_network_uri("davs://nuvem.local/remote.php/dav").unwrap();
    assert_eq!(davs.protocol, NetworkProtocol::WebDavs);
    assert_eq!(davs.host, "nuvem.local");

    assert!(parse_network_uri("/home/user/Documentos").is_none());
    assert!(parse_network_uri("https://example.com").is_none());
}

#[test]
fn credential_with_a_line_break_is_refused() {
    assert!(validate_credential_value("usuário", "admin").is_ok());
    assert!(validate_credential_value("senha", "abc\ndomain=evil").is_err());
}

#[test]
fn bookmarks_are_sorted_updated_saved_and_removed() {
    let tmp = TempDir::new().unwrap();
    let cfg = tmp.path().join("net-settings.json");
    let mut settings = ExplorerSettings::default();
    let bm_z = NetworkBookmark {
        name: "Zeta NAS".to_string(),
        protocol: NetworkProtocol::Smb,
        host: "192.168.1.20".to_string(),
        port: None,
        share_or_path: "Documentos".to_string(),
        username: Some("germano".to_string()),
        domain: Some("WORKGROUP".to_string()),
        prefer_kernel_cifs: false,
    };
    let bm_a = NetworkBookmark {
        name: "Alpha SFTP".to_string(),
        protocol: NetworkProtocol::Sftp,
        host: "10.0.0.5".to_string(),
        port: Some(2222),
        share_or_path: "srv/dados".to_string(),
        username: Some("admin".to_string()),
        domain: None,
        prefer_kernel_cifs: false,
    };
    settings.upsert_network_bookmark(bm_z.clone());
    settings.upsert_network_bookmark(bm_a.clone());
    assert_eq!(settings.network_bookmarks.len(), 2);
    assert_eq!(settings.network_bookmarks[0].name, "Alpha SFTP");
    assert_eq!(settings.network_bookmarks[0].share_or_path, "/srv/dados");
    assert_eq!(settings.network_bookmarks[1].name, "Zeta NAS");

    // Upsert existing bookmark updates fields instead of duplicating
    let bm_z_updated = NetworkBookmark {
        name: "Zeta Financeiro".to_string(),
        protocol: NetworkProtocol::Smb,
        host: "192.168.1.20".to_string(),
        port: None,
        share_or_path: "/documentos/".to_string(),
        username: Some("Administrador".to_string()),
        domain: Some("EMPRESA".to_string()),
        prefer_kernel_cifs: true,
    };
    settings.upsert_network_bookmark(bm_z_updated.clone());
    assert_eq!(settings.network_bookmarks.len(), 2);
    assert_eq!(settings.network_bookmarks[1].name, "Zeta Financeiro");
    assert_eq!(
        settings.network_bookmarks[1].username.as_deref(),
        Some("Administrador")
    );
    assert!(settings.network_bookmarks[1].prefer_kernel_cifs);

    settings.save_to(&cfg).unwrap();
    let mut reloaded = ExplorerSettings::load_from(&cfg);
    assert_eq!(reloaded.network_bookmarks, settings.network_bookmarks);

    // Mounted share matching & KIO-FUSE session disconnect
    let mounted = MountedNetworkShare {
        display_name: "192.168.1.20/Documentos (SMB)".to_string(),
        mount_point: tmp.path().join("kio-sim"),
        source: "smb://Administrador@192.168.1.20/Documentos".to_string(),
        protocol_label: "SMB".to_string(),
        unmount_kind: NetworkUnmountKind::SessionManaged,
    };
    assert!(mounted_share_matches_bookmark(
        &mounted,
        &reloaded.network_bookmarks[1]
    ));
    assert!(disconnect_network_share(&mounted).is_ok());

    // Delete connection and persist deletion in settings.json
    assert!(reloaded.remove_network_bookmark(&bm_z_updated));
    assert_eq!(reloaded.network_bookmarks.len(), 1);
    assert_eq!(reloaded.network_bookmarks[0].name, "Alpha SFTP");
    reloaded.save_to(&cfg).unwrap();
    let after_del = ExplorerSettings::load_from(&cfg);
    assert_eq!(after_del.network_bookmarks.len(), 1);
    assert_eq!(after_del.network_bookmarks[0].name, "Alpha SFTP");
}

#[test]
fn bookmark_without_port_from_an_old_version_loads() {
    let tmp = TempDir::new().unwrap();
    let legacy_cfg = tmp.path().join("legacy-net.json");
    fs::write(
        &legacy_cfg,
        r#"{"NetworkBookmarks":[{"Name":"Legado","Protocol":"Smb","Host":"192.168.1.92","ShareOrPath":"Publico","Username":"user","Domain":null,"PreferKernelCifs":false}]}"#,
    )
    .unwrap();
    let legacy = ExplorerSettings::load_from(&legacy_cfg);
    assert_eq!(legacy.network_bookmarks.len(), 1);
    assert_eq!(legacy.network_bookmarks[0].port, None);
    assert_eq!(legacy.network_bookmarks[0].host, "192.168.1.92");
}

#[cfg(target_os = "linux")]
#[test]
fn discovered_servers_are_merged_by_host() {
    // Avahi mDNS parser: merges protocols per host, prefers IPv4 over IPv6, skips loopback & fe80
    let avahi_raw = "\
+;eth0;IPv4;NAS;_smb._tcp;local
=;eth0;IPv6;Servidor\\032Escritorio;_smb._tcp;local;nas.local;fe80::1;445;
=;eth0;IPv4;Servidor\\032Escritorio;_smb._tcp;local;nas.local;192.168.1.20;445;
=;eth0;IPv4;Servidor\\032Escritorio;_sftp-ssh._tcp;local;nas.local;192.168.1.20;22;
=;lo;IPv4;Local;_smb._tcp;local;localhost;127.0.0.1;445;
=;eth0;IPv4;Impressora;_ipp._tcp;local;hp.local;192.168.1.30;631;
";
    let hosts = parse_avahi_output(avahi_raw);
    assert_eq!(hosts.len(), 1);
    assert_eq!(hosts[0].display_name, "Servidor Escritorio");
    assert_eq!(hosts[0].hostname, "nas.local");
    assert_eq!(hosts[0].address, "192.168.1.20");
    assert_eq!(
        hosts[0].protocols,
        vec![NetworkProtocol::Smb, NetworkProtocol::Sftp]
    );
}

#[cfg(target_os = "linux")]
#[test]
fn hidden_shares_are_left_out() {
    // smbclient -g -L parser: filters IPC$/ADMIN$/hidden $ shares
    let smb_raw = "\
Disk|Documentos|Arquivos da equipe
Disk|Backup|Backups diarios
Disk|ADMIN$|Remote Admin
IPC|IPC$|Remote IPC
Printer|HP_Laser|Impressora
";
    let shares = parse_smbclient_shares(smb_raw, "192.168.1.20");
    assert_eq!(shares.len(), 2);
    assert_eq!(shares[0].name, "Documentos");
    assert_eq!(shares[0].comment, "Arquivos da equipe");
    assert_eq!(shares[1].name, "Backup");
}
