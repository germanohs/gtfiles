//! O formulário e o diálogo na tela. Nada aqui usa a rede: as respostas são postas à mão.
use std::sync::mpsc;

use kit_rune::rune::{A11yAuditOptions, Key, Mods, Runtime};

use super::*;
use crate::gui::app::tests::{Folder, open, press};

fn form(host: &str) -> NetworkForm {
    NetworkForm {
        host: TextEdit::new(host),
        ..Default::default()
    }
}

/// A janela com o diálogo aberto.
fn show(name: &str, size: (f32, f32), dark: bool, form: NetworkForm) -> (Folder, Runtime<GtApp>) {
    let dir = Folder::new(name);
    let mut rt = open(&dir.0, size, dark);
    rt.update(|s, _| s.network = Some(form));
    rt.settle_all();
    rt.frame(1.0 / 60.0);
    (dir, rt)
}

fn write(rt: &mut Runtime<GtApp>, text: &str) {
    press(rt, Key::Text(text.into()), Mods::NONE);
}

fn shown(rt: &Runtime<GtApp>) -> &NetworkForm {
    rt.state.network.as_ref().expect("o diálogo está aberto")
}

fn focused(rt: &Runtime<GtApp>) -> Option<String> {
    let info = rt.elements().into_iter().find(|e| e.focused)?;
    info.accessible_name
}

fn found_hosts() -> Vec<DiscoveredHost> {
    let host =
        |name: &str, hostname: &str, address: &str, protocols: &[NetworkProtocol]| DiscoveredHost {
            display_name: name.into(),
            hostname: hostname.into(),
            address: address.into(),
            protocols: protocols.to_vec(),
        };
    vec![
        host(
            "NAS da sala",
            "nas.local",
            "192.168.0.10",
            &[NetworkProtocol::Smb, NetworkProtocol::Sftp],
        ),
        host("Oficina", "", "192.168.0.22", &[NetworkProtocol::Sftp]),
    ]
}

fn found_shares() -> Vec<NetworkShare> {
    [("Publico", "Arquivos de todos"), ("Fotos", "")]
        .map(|(name, comment)| NetworkShare {
            name: name.into(),
            comment: comment.into(),
            host: "nas.local".into(),
            protocol: NetworkProtocol::Smb,
        })
        .into()
}

#[test]
fn atalho_reutiliza_conexao_validada_sem_guardar_senha() {
    let form = NetworkForm {
        port: TextEdit::new(" 445 "),
        user: TextEdit::new(" pessoa "),
        password: TextEdit::new("exemplo").secure(),
        share: TextEdit::new("Pasta"),
        ..form(" servidor ")
    };
    let request = form.request().unwrap();
    assert_eq!(request.password.as_deref(), Some("exemplo"));
    let bookmark = form.bookmark(&request);
    assert_eq!(bookmark.name, "Pasta em servidor");
    let restored = NetworkForm::from_bookmark(&bookmark);
    assert_eq!(restored.host.text, "servidor");
    assert_eq!(restored.port.text, "445");
    assert_eq!(restored.user.text, "pessoa");
    assert_eq!(restored.share.text, "Pasta");
    assert!(restored.password.text.is_empty());
}

#[test]
fn endereco_inteiro_no_servidor_e_separado_e_a_senha_fica_fora_do_atalho() {
    let form = form("sftp://ana:segredo@nas.local:2222/dados");
    let request = form.request().unwrap();
    assert_eq!(request.protocol, NetworkProtocol::Sftp);
    assert_eq!(request.host, "nas.local");
    assert_eq!(request.port, Some(2222));
    assert_eq!(request.share_or_path, "/dados");
    assert_eq!(request.password.as_deref(), Some("segredo"));
    let saved = format!("{:?}", form.bookmark(&request));
    assert!(!saved.contains("segredo"), "{saved}");
}

#[test]
fn cada_erro_aponta_o_seu_campo() {
    let wrong = |form: NetworkForm| form.request().unwrap_err().0;
    assert_eq!(wrong(form("  ")), HOST);
    assert_eq!(wrong(form("smb://")), HOST);
    for port in ["0", "65536", "abc"] {
        assert_eq!(
            wrong(NetworkForm {
                port: TextEdit::new(port),
                ..form("nas")
            }),
            PORT
        );
    }
    assert_eq!(
        wrong(NetworkForm {
            user: TextEdit::new("a\nb"),
            ..form("nas")
        }),
        USER
    );
}

#[test]
fn o_teclado_preenche_corrige_e_cancela() {
    let (_dir, mut rt) = show("rede-teclado", (1000.0, 800.0), true, Default::default());
    assert_eq!(focused(&rt).as_deref(), Some("Servidor"));
    press(&mut rt, Key::Enter, Mods::NONE);
    assert_eq!(shown(&rt).error.as_ref().unwrap().0, HOST);
    write(&mut rt, "nas");
    assert!(shown(&rt).error.is_none(), "digitar tira o erro");
    rt.click(PORT);
    write(&mut rt, "99999");
    rt.click("net-connect");
    rt.frame(1.0 / 60.0);
    assert_eq!(shown(&rt).error.as_ref().unwrap().0, PORT);
    assert_eq!(focused(&rt).as_deref(), Some("Porta"), "vai para o erro");

    rt.click(PASSWORD);
    write(&mut rt, "segredo");
    assert_eq!(shown(&rt).password.text, "segredo");
    let spoken = format!("{:?}", rt.elements());
    assert!(!spoken.contains("segredo"), "a senha não aparece na tela");
    press(&mut rt, Key::Escape, Mods::NONE);
    assert!(rt.state.network.is_none(), "Esc fecha e descarta a senha");
    assert!(rt.state.ctrl.state.settings.network_bookmarks.is_empty());
}

/// Sem a pasta do SMB a conexão é recusada antes de chegar à rede.
#[cfg(target_os = "linux")]
#[test]
fn conectar_salva_o_atalho_fecha_e_mostra_a_falha() {
    let (_dir, mut rt) = show("rede-conectar", (1000.0, 800.0), true, Default::default());
    write(&mut rt, "nas");
    press(&mut rt, Key::Enter, Mods::NONE);
    assert!(rt.state.network.is_none());
    let saved = &rt.state.ctrl.state.settings.network_bookmarks;
    assert_eq!(saved.len(), 1);
    assert_eq!(saved[0].name, "nas");
    let limit = std::time::Instant::now() + std::time::Duration::from_secs(5);
    while rt.state.modal.is_none() {
        assert!(std::time::Instant::now() < limit, "a falha não apareceu");
        std::thread::sleep(std::time::Duration::from_millis(5));
        rt.update(|_, _| ());
        rt.frame(1.0 / 60.0);
    }
}

#[test]
fn escolher_na_lista_preenche_o_campo() {
    let start = NetworkForm {
        discovery: Request::Done(Ok(found_hosts())),
        ..Default::default()
    };
    let (_dir, mut rt) = show("rede-listas", (1000.0, 900.0), true, start);
    rt.click("net-host-0");
    assert_eq!(shown(&rt).host.text, "nas.local");
    rt.update(|s, _| {
        s.network.as_mut().unwrap().shares = Request::Done(Ok(found_shares()));
    });
    rt.click("net-share-1");
    assert_eq!(shown(&rt).share.text, "Fotos");

    // Sem nome na rede vale o endereço. O outro servidor não tem estas pastas.
    rt.click("net-host-1");
    assert_eq!(shown(&rt).host.text, "192.168.0.22");
    assert_eq!(shown(&rt).protocol, NetworkProtocol::Sftp);
    assert!(matches!(shown(&rt).shares, Request::Idle));
    assert!(rt.find(DOMAIN).is_none(), "domínio só existe no SMB");
    assert!(rt.find("net-list-shares").is_none());

    rt.click_by_role("combobox", "Protocolo");
    rt.click_by_role("option", "FTP");
    assert_eq!(shown(&rt).protocol, NetworkProtocol::Ftp);
    assert!(!shown(&rt).protocol_open);
}

#[test]
fn a_resposta_da_rede_aparece_e_a_consulta_some_com_o_dialogo() {
    let (send, wait) = mpsc::channel();
    let start = NetworkForm {
        shares: Request::Pending(wait),
        ..form("nas")
    };
    let (_dir, mut rt) = show("rede-espera", (1000.0, 900.0), true, start);
    let off = |key: &str| {
        let all = rt.elements();
        let found = all.iter().find(|e| e.key.as_deref() == Some(key));
        found.expect("o botão está na tela").disabled
    };
    assert!(off("net-list-shares"), "uma consulta por vez");
    assert!(!off("net-discover"));
    send.send(Err("acesso negado".into())).unwrap();
    rt.update(|_, _| ());
    rt.frame(1.0 / 60.0);
    assert!(matches!(shown(&rt).shares, Request::Done(Err(_))));

    let (send, wait) = mpsc::channel::<Result<Vec<DiscoveredHost>, String>>();
    rt.update(|s, _| s.network.as_mut().unwrap().discovery = Request::Pending(wait));
    rt.click("net-cancel");
    assert!(rt.state.network.is_none());
    assert!(send.send(Ok(Vec::new())).is_err(), "ninguém mais espera");
}

#[test]
fn o_dialogo_passa_na_auditoria_de_acessibilidade() {
    type State = (&'static str, fn() -> NetworkForm);
    let states: [State; 4] = [
        ("vazio", NetworkForm::default),
        ("listas", || NetworkForm {
            discovery: Request::Done(Ok(found_hosts())),
            shares: Request::Done(Ok(found_shares())),
            ..form("nas.local")
        }),
        ("falhas", || NetworkForm {
            discovery: Request::Done(Ok(Vec::new())),
            shares: Request::Done(Err("acesso negado".into())),
            error: Some((HOST, "Informe o servidor (nome ou IP).".into())),
            ..Default::default()
        }),
        ("protocolo", || NetworkForm {
            protocol_open: true,
            ..Default::default()
        }),
    ];
    let mut problems = Vec::new();
    for (dark, width) in [(false, 1200.0), (true, 800.0), (true, 500.0)] {
        for (name, start) in states {
            let (_dir, rt) = show("rede-auditoria", (width, 800.0), dark, start());
            let issues = rt.a11y_audit_with(&A11yAuditOptions::new().with_contrast(true));
            problems.extend(
                issues
                    .into_iter()
                    .map(|i| format!("{name}, tema escuro={dark}, {width} px: {i:?}")),
            );
        }
    }
    assert!(problems.is_empty(), "{}", problems.join("\n"));
}
