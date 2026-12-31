//! Testes da janela, sem abri-la: usam o mouse e o teclado como uma pessoa.
mod abas;
mod acessibilidade;
mod colunas;
mod duplicar;
mod foco;
mod ponteiro;
mod usabilidade;

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use kit_rune::rune::drag_out::DragOutStart;
use kit_rune::rune::{DragOutcome, Env, Key, KeyEvent, Mods, Runtime};

use super::*;
use crate::core::settings::ExplorerSettings;

/// Uma pasta de teste que some no fim.
pub(in crate::gui) struct Folder(pub PathBuf);

impl Folder {
    pub(in crate::gui) fn new(name: &str) -> Self {
        let path = std::env::temp_dir().join(format!("gt-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&path);
        std::fs::create_dir_all(&path).unwrap();
        Folder(path)
    }

    fn file(&self, name: &str) -> PathBuf {
        let path = self.0.join(name);
        std::fs::write(&path, name).unwrap();
        path
    }

    fn folder(&self, name: &str) -> PathBuf {
        let path = self.0.join(name);
        std::fs::create_dir(&path).unwrap();
        path
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// A janela aberta em `folder`, com as preferências padrão e sem gravá-las.
pub(in crate::gui) fn open(folder: &Path, size: (f32, f32), dark: bool) -> Runtime<GtApp> {
    let settings = ExplorerSettings {
        last_tabs: vec![folder.to_string_lossy().into_owned()],
        theme_mode: if dark {
            ThemeMode::Dark
        } else {
            ThemeMode::Light
        },
        ..Default::default()
    };
    open_with(settings, size, dark)
}

/// Como `open`, com as preferências `settings`.
fn open_with(settings: ExplorerSettings, size: (f32, f32), dark: bool) -> Runtime<GtApp> {
    let env = Env {
        system_dark: dark,
        scale: 1.0,
    };
    let mut rt = crate::gui::tests::test_window(settings).headless_runtime(size, env);
    rt.set_os_drag(true);
    rt.frame(0.0);
    settle(&mut rt);
    rt
}

/// Espera o que está em segundo plano: a leitura da pasta e as operações.
pub(in crate::gui) fn settle(rt: &mut Runtime<GtApp>) {
    let limit = Instant::now() + Duration::from_secs(20);
    loop {
        rt.frame(1.0 / 60.0);
        let st = &rt.state.ctrl.state;
        if !st.is_loading && !st.has_running_operations() && !rt.state.undo.busy() {
            break;
        }
        assert!(Instant::now() < limit, "a janela não terminou o que fazia");
        std::thread::sleep(Duration::from_millis(2));
    }
    rt.frame(1.0 / 60.0);
}

pub(in crate::gui) fn press(rt: &mut Runtime<GtApp>, key: Key, mods: Mods) {
    rt.key(KeyEvent { key, mods });
    rt.frame(1.0 / 60.0);
}

/// Leva animações e rolagens ao fim.
fn rest(rt: &mut Runtime<GtApp>) {
    rt.settle_all();
    rt.frame(1.0 / 60.0);
}

const SHIFT: Mods = Mods {
    shift: true,
    ..Mods::NONE
};

/// Os nomes selecionados, na ordem da lista.
fn chosen(rt: &Runtime<GtApp>) -> Vec<String> {
    let st = &rt.state.ctrl.state;
    let picked = |i: &&usize| rt.state.selected.contains(i);
    st.visible
        .iter()
        .filter(picked)
        .map(|&i| st.all_items[i].name.clone())
        .collect()
}

/// A chave na tela da linha com o item `name`.
pub(in crate::gui) fn row_of(rt: &Runtime<GtApp>, name: &str) -> String {
    let items = &rt.state.ctrl.state.all_items;
    let at = items.iter().position(|i| i.name == name).unwrap();
    format!("list-scroll/rows/i{at}")
}

/// O meio do nome do item, de onde ele é arrastado.
fn handle_of(rt: &Runtime<GtApp>, name: &str) -> (f32, f32) {
    let key = format!("{}/name/handle", row_of(rt, name));
    rt.find(&key)
        .unwrap_or_else(|| panic!("{key} não está na tela"))
}

fn drag(rt: &mut Runtime<GtApp>, from: (f32, f32), to: (f32, f32)) {
    rt.pointer_move(from.0, from.1);
    rt.pointer_down(from.0, from.1);
    for step in 1..=8 {
        let k = step as f32 / 8.0;
        rt.pointer_move(from.0 + (to.0 - from.0) * k, from.1 + (to.1 - from.1) * k);
        rt.frame(1.0 / 60.0);
    }
}

/// Puxa o item em `at`: o sistema assume o arrasto assim que o ponteiro anda.
fn begin_drag(rt: &mut Runtime<GtApp>, at: (f32, f32)) -> DragOutStart {
    rt.pointer_move(at.0, at.1);
    rt.pointer_down(at.0, at.1);
    rt.pointer_move(at.0 + 20.0, at.1);
    let out = rt.take_drag_out().expect("o sistema assume o arrasto");
    rt.frame(1.0 / 60.0);
    out
}

/// Arrasta de `from` até `to` pelo caminho do sistema: a janela entrega os arquivos e, sobre ela
/// mesma, os recebe de volta como faz com os de outro programa.
pub(in crate::gui) fn drag_files(
    rt: &mut Runtime<GtApp>,
    from: (f32, f32),
    to: (f32, f32),
    mods: Mods,
) {
    let out = begin_drag(rt, from);
    let offered = out.item.operations();
    let paths = out.item.paths().to_vec();
    for _ in 0..2 {
        rt.drag_files_with(paths.clone(), Some(to), mods, offered);
        rt.frame(1.0 / 60.0);
    }
    let chosen = rt.drop_feedback().and_then(|f| f.operation());
    rt.drop_files_with(paths, Some(to), mods, offered, chosen);
    rt.drag_end_sink()
        .borrow_mut()
        .push((out.path, DragOutcome::Moved));
    settle(rt);
}

#[test]
fn clique_teclado_e_retangulo_escolhem_itens() {
    let dir = Folder::new("selecao");
    for name in ["a.txt", "b.txt", "c.txt", "d.txt"] {
        dir.file(name);
    }
    let mut rt = open(&dir.0, (1000.0, 600.0), true);
    let at = handle_of(&rt, "b.txt");
    rt.pointer_down(at.0, at.1);
    rt.pointer_up(at.0, at.1);
    rt.frame(1.0 / 60.0);
    assert_eq!(chosen(&rt), ["b.txt"]);
    press(&mut rt, Key::Down, SHIFT);
    assert_eq!(chosen(&rt), ["b.txt", "c.txt"], "Shift estende");
    press(&mut rt, Key::Text("d".into()), Mods::NONE);
    assert_eq!(chosen(&rt), ["d.txt"], "a letra acha o item");

    // Do vazio abaixo das linhas até a segunda: o retângulo pega da segunda em diante.
    let second = handle_of(&rt, "b.txt");
    drag(&mut rt, (600.0, 500.0), (300.0, second.1));
    assert!(rt.find("band").is_some(), "o retângulo aparece");
    assert_eq!(chosen(&rt), ["b.txt", "c.txt", "d.txt"]);
    rt.pointer_up(300.0, second.1);
    rt.frame(1.0 / 60.0);
    assert!(rt.find("band").is_none());
    assert_eq!(chosen(&rt).len(), 3, "a seleção fica depois de soltar");

    rt.pointer_down(600.0, 500.0);
    rt.pointer_up(600.0, 500.0);
    rt.frame(1.0 / 60.0);
    assert!(chosen(&rt).is_empty(), "clique no vazio limpa");
}

#[test]
fn arrastar_para_uma_pasta_move_os_itens() {
    let dir = Folder::new("arraste");
    let target = dir.folder("destino");
    dir.file("um.txt");
    dir.file("dois.txt");
    let mut rt = open(&dir.0, (1000.0, 600.0), true);
    rt.update(|s, _| s.select_all());
    // A pasta também está na seleção: soltar nela mesma não faz nada.
    let folder = handle_of(&rt, "destino");
    let from = handle_of(&rt, "um.txt");
    drag_files(&mut rt, from, folder, Mods::NONE);
    assert!(dir.0.join("um.txt").exists());

    rt.update(|s, _| s.clear_selection());
    rt.frame(1.0 / 60.0);
    // Solto no vazio da própria pasta, também não.
    drag_files(&mut rt, from, (600.0, 500.0), Mods::NONE);
    assert_eq!(chosen(&rt), ["um.txt"], "arrastar seleciona o item");
    assert_eq!(std::fs::read_dir(&dir.0).unwrap().count(), 3);

    drag_files(&mut rt, from, folder, CTRL);
    assert!(target.join("um.txt").exists(), "Ctrl copia");
    assert!(dir.0.join("um.txt").exists());
    let from = handle_of(&rt, "dois.txt");
    drag_files(&mut rt, from, folder, Mods::NONE);
    assert!(target.join("dois.txt").exists(), "no mesmo disco, move");
    assert!(!dir.0.join("dois.txt").exists());
    assert!(rt.state.drag.is_none());
}

#[test]
fn a_linha_pedida_aparece_e_a_rolagem_volta_com_a_pasta() {
    let dir = Folder::new("rolagem");
    dir.folder("0-sub");
    for i in 0..300 {
        dir.file(&format!("{i:03}.txt"));
    }
    let mut rt = open(&dir.0, (1000.0, 600.0), true);
    press(&mut rt, Key::End, Mods::NONE);
    settle(&mut rt);
    assert!(
        rt.find(&row_of(&rt, "299.txt")).is_some(),
        "a última linha aparece"
    );
    let offset = rt.state.list.offset;
    assert!(offset > 1000.0, "{offset} de {}", rt.state.list.height);
    rt.update(|s, _| assert!(s.navigate(dir.0.join("0-sub"))));
    settle(&mut rt);
    assert_eq!(rt.state.ctrl.state.visible.len(), 0);
    rt.update(|s, _| assert!(s.navigate(dir.0.clone())));
    settle(&mut rt);
    settle(&mut rt);
    assert_eq!(rt.state.list.offset, offset);
}

/// A prévia de uma pasta grande chega na ordem do disco e é ordenada depois.
#[test]
fn mudar_a_ordem_nao_rola_a_lista() {
    let dir = Folder::new("ordem");
    for i in 0..200 {
        dir.file(&format!("{i:03}.txt"));
    }
    let mut rt = open(&dir.0, (900.0, 600.0), true);
    rt.update(|s, _| {
        let visible = std::sync::Arc::make_mut(&mut s.ctrl.state.visible);
        visible.reverse();
    });
    settle(&mut rt);
    assert_eq!(rt.state.list.offset, 0.0);
    assert!(
        rt.find(&row_of(&rt, "199.txt")).is_some(),
        "o topo é o novo primeiro item"
    );
}

#[test]
fn arrastar_para_fora_entrega_os_arquivos_ao_sistema() {
    let dir = Folder::new("para-fora");
    let (one, two) = (dir.file("a.txt"), dir.file("b.txt"));
    dir.file("c.txt");
    let mut rt = open(&dir.0, (1000.0, 600.0), true);
    let from = handle_of(&rt, "a.txt");
    rt.pointer_down(from.0, from.1);
    rt.pointer_up(from.0, from.1);
    press(&mut rt, Key::Down, SHIFT);
    let out = begin_drag(&mut rt, from);
    assert!(rt.state.drag.is_some());
    let mut sent = out.item.paths().to_vec();
    sent.sort();
    assert_eq!(sent, [one, two]);
    // O outro programa moveu o arquivo depois de receber: a lista percebe sozinha.
    std::fs::remove_file(dir.0.join("a.txt")).unwrap();
    let end = (out.path, DragOutcome::Moved);
    rt.drag_end_sink().borrow_mut().push(end);
    settle(&mut rt);
    settle(&mut rt);
    assert!(rt.state.drag.is_none());
    assert_eq!(rt.state.ctrl.state.visible.len(), 2);
}

#[test]
fn arquivos_soltos_na_janela_sao_copiados_para_a_pasta() {
    let (dir, other) = (Folder::new("soltos"), Folder::new("soltos-origem"));
    let source = other.file("nota.txt");
    let mut rt = open(&dir.0, (1000.0, 600.0), true);
    rt.drop_files(vec![source.clone()], Some((600.0, 400.0)));
    settle(&mut rt);
    assert!(dir.0.join("nota.txt").exists());
    assert!(source.exists(), "de outro programa sempre copia");
}

#[test]
fn a_lista_anda_com_um_arrasto_na_borda() {
    let dir = Folder::new("borda");
    for i in 0..60 {
        dir.file(&format!("{i:02}.txt"));
    }
    let mut rt = open(&dir.0, (1000.0, 600.0), true);
    let from = handle_of(&rt, "00.txt");
    let out = begin_drag(&mut rt, from);
    let paths = out.item.paths().to_vec();
    rt.drag_files_with(
        paths,
        Some((500.0, 560.0)),
        Mods::NONE,
        out.item.operations(),
    );
    let limit = Instant::now() + Duration::from_secs(5);
    while rt.state.list.offset < 60.0 {
        assert!(Instant::now() < limit, "a lista ficou parada");
        rt.frame(1.0 / 60.0);
        std::thread::sleep(Duration::from_millis(2));
    }
    rt.drag_files_leave();
    rt.frame(1.0 / 60.0);
    assert_eq!(rt.state.list.drag_scroll, 0.0);
}

const CTRL: Mods = Mods {
    cmd: true,
    ctrl: true,
    ..Mods::NONE
};

pub(in crate::gui) fn command(rt: &mut Runtime<GtApp>, letter: char) {
    press(rt, Key::Command(letter), CTRL);
}

fn type_text(rt: &mut Runtime<GtApp>, text: &str) {
    press(rt, Key::Text(text.into()), Mods::NONE);
}

#[test]
fn renomear_criar_e_apagar_pelo_teclado() {
    let dir = Folder::new("teclado");
    dir.file("a.txt");
    let mut rt = open(&dir.0, (1000.0, 600.0), true);
    press(&mut rt, Key::Down, Mods::NONE);
    press(&mut rt, Key::Function(2), Mods::NONE);
    rt.frame(1.0 / 60.0);
    // Só o nome vem marcado: digitar conserva a extensão.
    type_text(&mut rt, "novo");
    press(&mut rt, Key::Enter, Mods::NONE);
    settle(&mut rt);
    assert!(dir.0.join("novo.txt").exists());

    press(&mut rt, Key::Function(2), Mods::NONE);
    rt.frame(1.0 / 60.0);
    type_text(&mut rt, "outro");
    press(&mut rt, Key::Escape, Mods::NONE);
    settle(&mut rt);
    assert!(rt.state.rename.is_none());
    assert!(dir.0.join("novo.txt").exists(), "Esc desiste do nome");

    press(
        &mut rt,
        Key::Command('n'),
        Mods {
            shift: true,
            ..CTRL
        },
    );
    rt.frame(1.0 / 60.0);
    type_text(&mut rt, "criada");
    press(&mut rt, Key::Enter, Mods::NONE);
    settle(&mut rt);
    assert!(dir.0.join("criada").is_dir());

    rt.update(|s, _| s.select_all());
    press(&mut rt, Key::Delete, Mods::NONE);
    assert!(rt.state.modal.is_some(), "apagar sempre pergunta");
    press(&mut rt, Key::Escape, Mods::NONE);
    settle(&mut rt);
    assert!(rt.state.modal.is_none());
    assert!(dir.0.join("novo.txt").exists());
}

#[test]
fn endereco_e_abas_pelo_teclado() {
    let dir = Folder::new("endereco");
    let sub = dir.folder("sub");
    let mut rt = open(&dir.0, (1000.0, 600.0), true);
    let here = |rt: &Runtime<GtApp>| rt.state.ctrl.state.active_tab().current_path.clone();
    command(&mut rt, 'l');
    rt.frame(1.0 / 60.0);
    // O endereço vem todo marcado: digitar troca.
    type_text(&mut rt, &sub.to_string_lossy());
    press(&mut rt, Key::Enter, Mods::NONE);
    settle(&mut rt);
    assert_eq!(here(&rt), sub);
    assert!(rt.state.address.is_none());

    command(&mut rt, 'l');
    rt.frame(1.0 / 60.0);
    assert!(rt.state.address.is_some());
    press(&mut rt, Key::Escape, Mods::NONE);
    rt.frame(1.0 / 60.0);
    assert!(rt.state.address.is_none(), "Esc desiste do endereço");

    command(&mut rt, 't');
    settle(&mut rt);
    assert_eq!(rt.state.ctrl.state.tabs().len(), 2);
    press(
        &mut rt,
        Key::Up,
        Mods {
            alt: true,
            ..Mods::NONE
        },
    );
    settle(&mut rt);
    assert_eq!(here(&rt), dir.0);
    press(&mut rt, Key::Tab, CTRL);
    settle(&mut rt);
    assert_eq!(here(&rt), sub, "Ctrl+Tab troca de aba");
    command(&mut rt, 'w');
    settle(&mut rt);
    assert_eq!(rt.state.ctrl.state.tabs().len(), 1);
    assert_eq!(here(&rt), dir.0);
}

/// A primeira montagem não deve criar uma chave por arquivo fora da tela.
/// A última linha fica em um bloco parcial e ainda precisa aparecer ao pressionar End.
#[test]
fn lista_grande_limita_chaves_e_mostra_a_ultima_linha() {
    use crate::gui::filelist::KEY_COUNT;
    let dir = Folder::new("janela-longa");
    let mut rt = open(&dir.0, (1000.0, 600.0), true);
    let base = crate::core::models::ExplorerItem::from_path(&dir.0).unwrap();
    const N: usize = 50_003;
    rt.update(|s, _| {
        let st = &mut s.ctrl.state;
        st.all_items = std::sync::Arc::new(
            (0..N)
                .map(|n| crate::core::models::ExplorerItem {
                    name: format!("{n:05}.txt"),
                    full_path: dir.0.join(format!("{n:05}.txt")),
                    is_directory: false,
                    ..base.clone()
                })
                .collect(),
        );
        st.visible = std::sync::Arc::new((0..N).collect());
    });
    KEY_COUNT.with(|n| n.set(0));
    settle(&mut rt);
    let count = KEY_COUNT.with(|n| n.get());
    assert!(count < 2000, "{count} chaves de itens na montagem inicial");
    let visible = |rt: &Runtime<GtApp>, name: &str| {
        rt.elements().iter().any(|el| {
            !el.exiting
                && el.role == "option"
                && el.rect[1] >= 0.0
                && el.rect[1] + el.rect[3] <= 600.0
                && el
                    .accessible_name
                    .as_deref()
                    .is_some_and(|label| label.starts_with(name))
        })
    };
    assert!(visible(&rt, "00000.txt"));
    press(&mut rt, Key::End, Mods::NONE);
    settle(&mut rt);
    assert!(visible(&rt, "50002.txt"));
    assert_eq!(rt.state.cursor_row, Some(N - 1));
    press(&mut rt, Key::Home, Mods::NONE);
    settle(&mut rt);
    assert!(visible(&rt, "00000.txt"));
    assert_eq!(rt.state.cursor_row, Some(0));

    // A quantidade de blocos não muda. O conteúdo e a posição do item mudam.
    rt.click("header/name");
    let limit = Instant::now() + Duration::from_secs(10);
    while rt.state.list.sorting.is_some() {
        assert!(Instant::now() < limit, "a ordenação não terminou");
        std::thread::sleep(Duration::from_millis(2));
        rt.frame(1.0 / 60.0);
    }
    rest(&mut rt);
    assert!(visible(&rt, "50002.txt"));
    assert!(!visible(&rt, "00000.txt"));
    assert_eq!(chosen(&rt), ["00000.txt"]);
    assert_eq!(rt.state.cursor_row, Some(N - 1));
    press(&mut rt, Key::Function(2), Mods::NONE);
    settle(&mut rt);
    assert_eq!(rt.state.rename, Some(0));
    assert!(rt.find("rename").is_some());
    press(&mut rt, Key::Escape, Mods::NONE);
    settle(&mut rt);
    assert!(rt.state.rename.is_none());
    assert!(visible(&rt, "00000.txt"));
}

/// Medição, não teste: `cargo test --release lista_enorme -- --ignored --nocapture`.
#[test]
#[ignore = "medição"]
fn lista_enorme() {
    let dir = Folder::new("enorme");
    let mut rt = open(&dir.0, (1200.0, 800.0), true);
    for count in [10_000usize, 100_000, 1_000_000] {
        let items: Vec<_> = (0..count)
            .map(|i| crate::core::models::ExplorerItem {
                full_path: format!("/tmp/{i:07}.txt").into(),
                name: format!("{i:07}.txt"),
                is_directory: false,
                is_symlink: false,
                created: None,
                modified: None,
                accessed: None,
                extension: "TXT".into(),
                size: i as u64,
                content_matches: None,
            })
            .collect();
        rt.update(|s, _| {
            s.ctrl.state.all_items = std::sync::Arc::new(items);
            s.ctrl.state.visible = std::sync::Arc::new((0..count).collect());
        });
        let time = |f: &mut dyn FnMut()| {
            let start = Instant::now();
            f();
            start.elapsed().as_secs_f64() * 1000.0
        };
        let first = time(&mut || {
            rt.frame(1.0 / 60.0);
        });
        let mut wheel = Vec::new();
        for _ in 0..120 {
            wheel.push(time(&mut || {
                rt.wheel(600.0, 400.0, -240.0);
                rt.frame(1.0 / 60.0);
            }));
        }
        let mut keys = Vec::new();
        for _ in 0..60 {
            keys.push(time(&mut || press(&mut rt, Key::Down, Mods::NONE)));
        }
        let end = time(&mut || press(&mut rt, Key::End, Mods::NONE));
        let median = |v: &mut Vec<f64>| {
            v.sort_by(f64::total_cmp);
            (v[v.len() / 2], v[v.len() - 1])
        };
        println!(
            "{count}: 1º quadro {first:.1} ms · roda {:.2?} ms · seta {:.2?} ms · End {end:.1} ms",
            median(&mut wheel),
            median(&mut keys)
        );
    }
}
