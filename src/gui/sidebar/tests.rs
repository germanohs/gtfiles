//! Testes do painel esquerdo, sem abrir janela: mouse e teclado sobre pastas de teste e unidades
//! inventadas.
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use kit_rune::rune::{A11yAuditOptions, Key, Mods, Runtime};

use super::tree::folder_key;
use super::*;
use crate::core::models::Place;
use crate::core::network_models::{NetworkProtocol, NetworkUnmountKind};
use crate::gui::app::tests::{Folder, drag_files, open, press, settle};
use crate::gui::modals::Modal;
use crate::platform::paths::home_dir;

const FRAME: f64 = 1.0 / 60.0;

/// Espera a leitura das subpastas e das unidades.
fn settle_panel(rt: &mut Runtime<GtApp>) {
    let limit = Instant::now() + Duration::from_secs(20);
    let ready =
        |s: &GtApp| s.sidebar.tree.pending.is_empty() && !s.ctrl.state.storage_volumes.is_empty();
    while !ready(&rt.state) {
        assert!(Instant::now() < limit, "o painel não terminou de carregar");
        std::thread::sleep(Duration::from_millis(2));
        rt.frame(FRAME);
    }
    settle(rt);
}

/// A linha de `path` na árvore, a partir de Início quando a pasta está dentro dele.
fn node(path: &Path) -> String {
    format!("tree/{}", folder_key(!path.starts_with(home_dir()), path))
}

/// Rola o painel até a linha `key`.
fn show(rt: &mut Runtime<GtApp>, key: &str) -> (f32, f32) {
    let row = key.rsplit('/').next().unwrap().to_string();
    rt.update(|_, tx| tx.scroll_into_view(row));
    rt.settle_all();
    rt.frame(FRAME);
    rt.find(key)
        .unwrap_or_else(|| panic!("{key} não está na tela"))
}

/// Uma pasta com `sub/neta` e `vazia`, à mostra na árvore.
fn panel(name: &str) -> (Folder, Runtime<GtApp>) {
    let dir = Folder::new(name);
    std::fs::create_dir_all(dir.0.join("sub/neta")).unwrap();
    std::fs::create_dir(dir.0.join("vazia")).unwrap();
    let mut rt = open(&dir.0, (1000.0, 700.0), true);
    // A pasta temporária pode estar em um diretório oculto.
    rt.update(|s, _| s.set_show_hidden(true));
    settle_panel(&mut rt);
    rt.click("arvore-action");
    settle_panel(&mut rt);
    let row = node(&dir.0);
    show(&mut rt, &row);
    rt.click(&format!("{row}/caret"));
    settle_panel(&mut rt);
    show(&mut rt, &node(&dir.0.join("vazia")));
    (dir, rt)
}

fn here(rt: &Runtime<GtApp>) -> &Path {
    &rt.state.ctrl.state.active_tab().current_path
}

fn is_open(rt: &Runtime<GtApp>, path: &Path) -> bool {
    rt.state.sidebar.tree.expanded.contains(path)
}

#[test]
fn seta_abre_nome_navega_e_dois_cliques_expandem() {
    let (dir, mut rt) = panel("lateral-cliques");
    let (sub, child) = (dir.0.join("sub"), dir.0.join("sub/neta"));
    rt.click(&format!("{}/caret", node(&sub)));
    settle_panel(&mut rt);
    assert!(is_open(&rt, &sub));
    assert_eq!(here(&rt), dir.0, "a seta não muda de pasta");
    assert!(rt.find(&node(&child)).is_some(), "a subpasta aparece");

    let row = node(&sub);
    rt.click(&row);
    settle_panel(&mut rt);
    assert_eq!(here(&rt), sub);
    assert_eq!(rt.state.nav_focus.as_deref(), Some(sub.as_path()));
    // Uma pasta lida e sem subpastas perde a seta.
    rt.click(&format!("{}/caret", node(&child)));
    settle_panel(&mut rt);
    assert!(rt.find(&format!("{}/caret", node(&child))).is_none());

    // Dois cliques: o primeiro abre a pasta, o segundo a recolhe na árvore.
    let (x, y) = show(&mut rt, &node(&sub));
    for _ in 0..90 {
        rt.frame(FRAME);
    }
    for _ in 0..2 {
        rt.pointer_down(x, y);
        rt.pointer_up(x, y);
    }
    settle_panel(&mut rt);
    assert!(!is_open(&rt, &sub));
    assert!(rt.find(&node(&child)).is_none());

    // O clique no painel não prende as setas nele: elas continuam a andar na lista.
    press(&mut rt, Key::Down, Mods::NONE);
    assert_eq!(rt.state.cursor_row, Some(0));
    assert_eq!(rt.state.nav_focus, None);
}

#[test]
fn teclado_anda_abre_e_fecha_na_arvore() {
    let (dir, mut rt) = panel("lateral-teclado");
    let (sub, child) = (dir.0.join("sub"), dir.0.join("sub/neta"));
    let key = folder_key(!dir.0.starts_with(home_dir()), &sub);
    rt.update(|_, tx| tx.focus(key, true));
    rt.frame(FRAME);
    press(&mut rt, Key::Right, Mods::NONE);
    settle_panel(&mut rt);
    assert!(is_open(&rt, &sub));
    press(&mut rt, Key::Down, Mods::NONE);
    press(&mut rt, Key::Enter, Mods::NONE);
    settle_panel(&mut rt);
    assert_eq!(
        here(&rt),
        child,
        "Enter abre a pasta em que as setas pararam"
    );
    press(&mut rt, Key::Up, Mods::NONE);
    press(&mut rt, Key::Left, Mods::NONE);
    settle_panel(&mut rt);
    assert!(!is_open(&rt, &sub), "a seta para a esquerda recolhe");
    // Alt+← continua sendo voltar, e não recolher.
    let alt = Mods {
        alt: true,
        ..Mods::NONE
    };
    press(&mut rt, Key::Left, alt);
    settle_panel(&mut rt);
    assert_eq!(here(&rt), dir.0);
}

#[test]
fn soltar_numa_pasta_da_arvore_move_o_item() {
    let (dir, mut rt) = panel("lateral-soltar");
    std::fs::write(dir.0.join("nota.txt"), "x").unwrap();
    rt.update(|s, _| s.reload_keep_selection());
    settle_panel(&mut rt);
    let items = &rt.state.ctrl.state.all_items;
    let at = items.iter().position(|i| i.name == "nota.txt").unwrap();
    let from = rt
        .find(&format!("list-scroll/rows/i{at}/name/handle"))
        .unwrap();
    let empty = dir.0.join("vazia");
    let to = show(&mut rt, &node(&empty));
    drag_files(&mut rt, from, to, Mods::NONE);
    settle_panel(&mut rt);
    assert!(empty.join("nota.txt").exists());
    assert!(!dir.0.join("nota.txt").exists());
}

#[test]
fn grupos_abrem_e_fecham_e_o_inicio_segue_as_preferencias() {
    let (_dir, mut rt) = panel("lateral-grupos");
    show(&mut rt, "arvore");
    rt.click("arvore");
    assert!(rt.find("tree").is_none());
    assert!(rt.state.section_collapsed("arvore"));
    rt.click("arvore");
    assert!(rt.find("tree").is_some());

    rt.update(|s, _| {
        s.ctrl.state.settings.start_closed = vec!["rede".into(), "inicio".into()];
        s.apply_sidebar_start_state();
    });
    settle_panel(&mut rt);
    let expanded = &rt.state.sidebar.tree.expanded;
    assert_eq!(expanded.len(), 1, "só Sistema de arquivos começa aberto");
    assert!(expanded.contains(&crate::platform::paths::fallback_root()));
    assert!(rt.find("connect").is_none(), "Rede começa fechada");
    assert!(!rt.state.section_collapsed("arvore"));
}

#[test]
fn ocultos_mantem_a_lista_dos_nos_abertos_ate_a_nova_chegar() {
    let (dir, mut rt) = panel("lateral-ocultos");
    let (open, closed) = (dir.0.join("aberta"), dir.0.join("fechada"));
    rt.update(|app, _| {
        let old = Arc::new(vec![("velha".to_string(), open.join("velha"))]);
        app.sidebar.tree.expanded = [open.clone()].into();
        let children = &mut app.sidebar.tree.children;
        children.insert(open.clone(), old.clone());
        children.insert(closed.clone(), Default::default());
        // Já lido: tree_request não pede de novo.
        app.tree_request(&open);
        assert!(app.sidebar.tree.pending.is_empty());
        let show = !app.ctrl.state.show_hidden;
        app.set_show_hidden(show);
        app.tree_refresh(&open);
        // O nó aberto mostra a lista antiga até a resposta e só o último pedido vale; o fechado é esquecido.
        let tree = &app.sidebar.tree;
        assert!(Arc::ptr_eq(&tree.children[&open], &old));
        assert!(!tree.children.contains_key(&closed));
        assert_eq!(tree.pending.len(), 1);
    });
}

fn volume(name: &str, mount_point: Option<PathBuf>) -> StorageVolume {
    StorageVolume {
        display_name: format!("{name} · 32,00 GB"),
        short_label: name.into(),
        device_path: Some(format!("/dev/gt-teste-{name}").into()),
        parent_disk: None,
        mount_point,
        fs_type: "exfat".into(),
        size_bytes: 32 << 30,
        is_removable: true,
        is_system_root: false,
        is_encrypted: false,
        tooltip: format!("{name}\nDispositivo removível / USB"),
    }
}

/// Unidades, favoritos e rede inventados: nada aqui toca em disco ou servidor de verdade.
fn fill(app: &mut GtApp, dir: &Path) {
    let server = |name: &str, host: &str| NetworkBookmark {
        name: name.into(),
        protocol: NetworkProtocol::Smb,
        host: host.into(),
        port: None,
        share_or_path: "dados".into(),
        username: None,
        domain: None,
        prefer_kernel_cifs: false,
    };
    let st = &mut app.ctrl.state;
    let mut locked = volume("cofre", None);
    locked.is_encrypted = true;
    st.storage_volumes = vec![
        volume("pendrive", Some(dir.join("sub"))),
        volume("solto", None),
        locked,
    ];
    st.favorites = vec![Place {
        name: "Vazia".into(),
        path: dir.join("vazia"),
    }];
    st.mounted_network_shares = vec![MountedNetworkShare {
        display_name: "dados em nas".into(),
        mount_point: dir.join("vazia"),
        source: "//nas/dados".into(),
        protocol_label: "SMB".into(),
        unmount_kind: NetworkUnmountKind::SessionManaged,
    }];
    st.settings.network_bookmarks = vec![server("NAS", "nas"), server("Trabalho", "srv")];
}

fn open_menu(rt: &mut Runtime<GtApp>, key: &str) {
    let (x, y) = show(rt, key);
    rt.pointer_move(x, y);
    rt.secondary_down(x, y);
    rt.secondary_up(x, y);
    rt.settle_all();
    rt.frame(FRAME);
}

#[test]
fn duplicar_pasta_na_arvore_atualiza_o_pai_sem_navegar() {
    let (dir, mut rt) = panel("arvore-duplicar");
    let parent = dir.0.join("sub");
    let source = parent.join("neta");
    std::fs::write(source.join("main.rs"), b"arquivo").unwrap();
    rt.click(&format!("{}/caret", node(&parent)));
    settle_panel(&mut rt);
    open_menu(&mut rt, &node(&source));
    rt.click_by_role("menuitem", t!("Duplicar", "Duplicate"));
    settle(&mut rt);
    settle_panel(&mut rt);
    let created = parent.join("neta (2)");
    assert_eq!(here(&rt), dir.0);
    assert_eq!(std::fs::read(created.join("main.rs")).unwrap(), b"arquivo");
    assert!(
        rt.state.sidebar.tree.children[&parent]
            .iter()
            .any(|(_, p)| *p == created)
    );
    rt.update(|s, _| s.undo_last());
    rt.settle_all();
    rt.frame(FRAME);
    rt.click("confirm");
    settle(&mut rt);
    settle_panel(&mut rt);
    assert!(source.join("main.rs").exists() && !created.exists());
    assert!(
        rt.state.sidebar.tree.children[&parent]
            .iter()
            .all(|(_, p)| *p != created)
    );
}

/// Os itens do menu que o botão direito abre na linha `key`.
fn menu_of(rt: &mut Runtime<GtApp>, key: &str) -> Vec<String> {
    open_menu(rt, key);
    let items = rt.elements().into_iter();
    let labels = items
        .filter(|e| e.role == "menuitem")
        .filter_map(|e| e.accessible_name)
        .collect();
    press(rt, Key::Escape, Mods::NONE);
    rt.settle_all();
    rt.frame(FRAME);
    assert!(rt.state.menu.is_none());
    labels
}

#[test]
fn cada_tipo_de_linha_tem_o_seu_menu() {
    let (dir, mut rt) = panel("lateral-menus");
    rt.update(|s, _| fill(s, &dir.0));
    rt.frame(FRAME);
    let folder = menu_of(&mut rt, &node(&dir.0.join("sub")));
    assert_eq!(
        folder,
        [
            t!("Recortar", "Cut"),
            t!("Copiar", "Copy"),
            t!("Duplicar", "Duplicate"),
            t!("Colar dentro", "Paste inside"),
            t!("Abrir em nova aba", "Open in new tab"),
            t!("Abrir no terminal", "Open in terminal"),
            t!("Propriedades", "Properties"),
            t!("Favoritar", "Add to favorites")
        ]
    );
    assert_eq!(
        menu_of(&mut rt, "favorite-0"),
        [
            t!("Abrir em nova aba", "Open in new tab"),
            t!("Remover dos favoritos", "Remove from favorites")
        ]
    );
    assert_eq!(
        menu_of(&mut rt, "volume-0"),
        [
            t!("Abrir", "Open"),
            t!("Abrir em nova aba", "Open in new tab"),
            t!("Propriedades", "Properties"),
            t!("Desmontar", "Unmount"),
            t!("Ejetar com segurança", "Safely eject")
        ]
    );
    assert_eq!(
        menu_of(&mut rt, "volume-1"),
        [t!("Montar", "Mount"), t!("Propriedades", "Properties")]
    );
    assert_eq!(
        menu_of(&mut rt, "volume-2"),
        [
            t!("Desbloquear e montar…", "Unlock and mount…"),
            t!("Propriedades", "Properties")
        ]
    );
    assert_eq!(
        menu_of(&mut rt, "share-0"),
        [t!("Abrir", "Open"), t!("Desconectar", "Disconnect")]
    );
    assert_eq!(
        menu_of(&mut rt, "server-1"),
        [
            t!("Conectar…", "Connect…"),
            t!("Remover atalho", "Remove shortcut")
        ]
    );
    // O atalho de um servidor já montado não aparece de novo.
    assert!(rt.find("server-0").is_none());
}

#[test]
fn unidades_favoritos_e_rede_respondem_ao_clique() {
    let (dir, mut rt) = panel("lateral-lugares");
    rt.update(|s, _| fill(s, &dir.0));
    rt.frame(FRAME);
    show(&mut rt, "volume-2");
    rt.click("volume-2");
    assert!(
        matches!(&rt.state.modal, Some(Modal::LuksPassword { label, .. }) if label.contains("cofre"))
    );
    press(&mut rt, Key::Escape, Mods::NONE);
    settle(&mut rt);

    show(&mut rt, "volume-0");
    rt.click("volume-0");
    settle(&mut rt);
    assert_eq!(here(&rt), dir.0.join("sub"));
    show(&mut rt, "favorite-0");
    rt.click("favorite-0");
    settle(&mut rt);
    assert_eq!(here(&rt), dir.0.join("vazia"));
    assert_eq!(rt.state.nav_focus, Some(dir.0.join("vazia")));

    // O botão ao lado do título tira dos favoritos a pasta aberta e, de novo, a devolve.
    show(&mut rt, "favoritos-action");
    rt.click("favoritos-action");
    assert!(rt.state.ctrl.state.favorites.is_empty());
    rt.click("favoritos-action");
    assert_eq!(rt.state.ctrl.state.favorites.len(), 1);

    assert!(rt.state.network.is_none());
    show(&mut rt, "server-1");
    rt.click("server-1");
    assert!(rt.state.network.is_some(), "o atalho abre a conexão");
}

#[test]
fn o_leitor_de_tela_distingue_o_atalho_de_uma_pasta_com_o_mesmo_nome() {
    let dir = Folder::new("lateral-atalho");
    let mut rt = open(&dir.0, (1000.0, 700.0), true);
    let home = home_dir();
    let name = t!("Início", "Home");
    let child = home.join(name);
    rt.update(|s, _| {
        let tree = &mut s.sidebar.tree;
        tree.pending.clear();
        tree.expanded.insert(home.clone());
        tree.pending.insert(u64::MAX, home.clone());
        s.on_tree_children(u64::MAX, vec![(name.to_string(), child.clone())]);
    });
    rt.frame(FRAME);
    let label = |path: &Path| {
        let key = folder_key(false, path);
        rt.elements()
            .into_iter()
            .find(|e| e.key.as_deref() == Some(&key) && !e.exiting)
            .and_then(|e| e.accessible_name)
            .expect("linha da árvore com nome acessível")
    };
    assert_eq!(label(&child), name);
    assert_eq!(label(&home), format!("{name} ({})", home.display()));
}

#[test]
fn pastas_profundas_mantem_o_nome_e_a_seta_em_areas_distintas() {
    let dir = Folder::new("lateral-profunda");
    let mut rt = open(&dir.0, (1000.0, 1100.0), true);
    settle_panel(&mut rt);
    let mut parent = home_dir();
    rt.update(|s, _| {
        s.sidebar.tree.expanded.clear();
        s.sidebar.tree.children.clear();
        // Projetos aninhados com nomes repetidos em níveis diferentes.
        for depth in 1..=14 {
            let child = parent.join("src");
            s.sidebar.tree.expanded.insert(parent.clone());
            s.sidebar.tree.pending.insert(depth, parent.clone());
            s.on_tree_children(depth, vec![("src".to_owned(), child.clone())]);
            parent = child;
        }
    });
    rt.frame(FRAME);
    let row = node(&parent);
    let (center, _) = show(&mut rt, &row);
    let (caret, _) = rt.find(&format!("{row}/caret")).unwrap();
    assert!(caret + 10.0 < center, "seta {caret}, centro {center}");
    let names: std::collections::HashSet<_> = rt
        .elements()
        .into_iter()
        .filter(|e| e.path.contains("/tree/") && !e.exiting)
        .filter_map(|e| e.accessible_name)
        .filter(|name| name.starts_with("src"))
        .collect();
    assert_eq!(names.len(), 14);
}

#[test]
fn o_painel_passa_na_auditoria_de_acessibilidade() {
    let mut problems = Vec::new();
    for dark in [true, false] {
        let dir = Folder::new(&format!("lateral-auditoria-{dark}"));
        std::fs::create_dir_all(dir.0.join("sub/neta")).unwrap();
        let mut rt = open(&dir.0, (1000.0, 900.0), dark);
        rt.click("arvore-action");
        settle_panel(&mut rt);
        rt.update(|s, _| fill(s, &dir.0));
        rt.frame(FRAME);
        rt.settle_all();
        rt.frame(FRAME);
        let inside = |key: &Option<String>| {
            let mut all = rt.elements().into_iter();
            all.any(|e| e.key == *key && e.path.contains("/sidebar/"))
        };
        let issues = rt.a11y_audit_with(&A11yAuditOptions::new().with_contrast(true));
        let ours = issues.into_iter().filter(|issue| inside(&issue.key));
        problems.extend(ours.map(|issue| format!("tema escuro={dark}: {issue:?}")));
    }
    assert!(problems.is_empty(), "{}", problems.join("\n"));
}

#[test]
fn milhares_de_pastas_abertas_montam_so_as_linhas_a_vista() {
    let (dir, mut rt) = panel("lateral-enorme");
    let sub = dir.0.join("sub");
    let many = (0..20_000)
        .map(|i| (format!("{i:05}"), sub.join(format!("{i:05}"))))
        .collect();
    rt.click(&format!("{}/caret", node(&sub)));
    settle_panel(&mut rt);
    rt.update(|s, _| {
        s.sidebar.tree.pending.insert(u64::MAX, sub.clone());
        s.on_tree_children(u64::MAX, many);
    });
    rt.frame(FRAME);
    assert!(rt.state.sidebar.tree.rows().len() > 20_000);
    let mounted = |rt: &Runtime<GtApp>| {
        let all = rt.elements();
        all.iter().filter(|e| e.role == "treeitem").count()
    };
    assert!((1..200).contains(&mounted(&rt)), "{}", mounted(&rt));
    show(&mut rt, &node(&sub.join("19999")));
    assert!((1..200).contains(&mounted(&rt)), "{}", mounted(&rt));
}

/// O segundo clique cai no fundo escurecido, que não fecha o diálogo.
#[test]
fn clique_duplo_abre_o_dialogo_de_rede_e_ele_fica() {
    let (dir, mut rt) = panel("lateral-duplo");
    rt.update(|s, _| fill(s, &dir.0));
    rt.frame(FRAME);
    for key in ["connect", "server-1"] {
        let (x, y) = show(&mut rt, key);
        for _ in 0..2 {
            rt.pointer_move(x, y);
            rt.pointer_down(x, y);
            rt.pointer_up(x, y);
            rt.frame(FRAME);
        }
        assert!(rt.state.network.is_some(), "{key}");
        press(&mut rt, Key::Escape, Mods::NONE);
        assert!(rt.state.network.is_none(), "Esc continua fechando");
        rt.settle_all();
        rt.frame(FRAME);
    }
}

/// O segundo clique cai no fundo escurecido, que não fecha o pedido da senha.
#[test]
fn clique_duplo_na_unidade_criptografada_pede_a_senha() {
    let (dir, mut rt) = panel("lateral-cofre");
    rt.update(|s, _| fill(s, &dir.0));
    rt.frame(FRAME);
    let (x, y) = show(&mut rt, "volume-2");
    for _ in 0..2 {
        rt.pointer_move(x, y);
        rt.pointer_down(x, y);
        rt.pointer_up(x, y);
        rt.frame(FRAME);
    }
    assert!(matches!(rt.state.modal, Some(Modal::LuksPassword { .. })));
}

#[test]
fn o_leitor_de_tela_distingue_pastas_iguais_em_projetos_diferentes() {
    let dir = Folder::new("lateral-dois-projetos");
    let mut rt = open(&dir.0, (1100.0, 900.0), true);
    let home = home_dir();
    let projects = [home.join("editor"), home.join("terminal")];
    rt.update(|s, _| {
        let tree = &mut s.sidebar.tree;
        tree.pending.clear();
        tree.expanded.clear();
        tree.expanded.insert(home.clone());
        tree.expanded.extend(projects.iter().cloned());
        let files = projects
            .iter()
            .map(|p| {
                (
                    p.file_name().unwrap().to_string_lossy().into_owned(),
                    p.clone(),
                )
            })
            .collect();
        tree.pending.insert(0, home.clone());
        s.on_tree_children(0, files);
        for p in &projects {
            s.sidebar.tree.pending.insert(0, p.clone());
            s.on_tree_children(0, vec![("src".into(), p.join("src"))]);
        }
    });
    rt.frame(FRAME);
    let label = |path: &Path| {
        let key = folder_key(false, path);
        rt.elements()
            .into_iter()
            .find(|e| !e.exiting && e.key.as_deref() == Some(&key))
            .and_then(|e| e.accessible_name)
            .unwrap()
    };
    assert_eq!(label(&projects[0]), "editor");
    for p in projects {
        let src = p.join("src");
        let name = label(&src);
        assert!(
            name.starts_with("src") && name.contains(p.file_name().unwrap().to_str().unwrap()),
            "{name}"
        );
    }
}

#[test]
fn a_seta_nao_ocupa_o_centro_da_linha_em_pastas_profundas() {
    let dir = Folder::new("lateral-24-niveis");
    let mut rt = open(&dir.0, (1100.0, 850.0), true);
    let mut last = home_dir();
    rt.update(|s, _| {
        s.sidebar.tree.pending.clear();
        s.sidebar.tree.expanded.clear();
        for depth in 1..=24 {
            let name = format!("nivel-{depth:02}");
            let child = last.join(&name);
            s.sidebar.tree.expanded.insert(last.clone());
            s.sidebar.tree.pending.insert(0, last.clone());
            s.on_tree_children(0, vec![(name, child.clone())]);
            last = child;
        }
    });
    rt.frame(FRAME);
    for path in last.ancestors().take(24) {
        let key = node(path);
        let (x, _) = show(&mut rt, &key);
        let (caret, _) = rt.find(&format!("{key}/caret")).unwrap();
        assert!(caret + 10.0 < x, "seta em {caret}, centro em {x}, {path:?}");
        let label = rt
            .elements()
            .into_iter()
            .find(|e| {
                !e.exiting && e.text.as_deref() == path.file_name().and_then(|name| name.to_str())
            })
            .unwrap();
        assert!(label.rect[2] > 36.0, "nome sem espaço em {path:?}");
    }
}
