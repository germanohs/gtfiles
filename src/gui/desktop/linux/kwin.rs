//! Regra de janela do KWin que lembra a posição do GT Files no KDE com Wayland.
use std::path::PathBuf;
use std::process::{Command, Stdio};

use crate::gui::desktop::{APP_ID, KwinRule};
use crate::platform::tools::has_command;

fn kwinrules_path() -> PathBuf {
    std::env::var_os("XDG_CONFIG_HOME")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| crate::platform::paths::home_dir().join(".config"))
        .join("kwinrulesrc")
}

/// Valor de `chave=` dentro de `[grupo]`, se existir.
fn kwin_value<'a>(text: &'a str, group: &str, key: &str) -> Option<&'a str> {
    let mut current = "";
    for line in text.lines().map(str::trim) {
        if let Some(name) = line.strip_prefix('[').and_then(|l| l.strip_suffix(']')) {
            current = name;
        } else if current == group
            && let Some((k, v)) = line.split_once('=')
            && k == key
        {
            return Some(v);
        }
    }
    None
}

/// Lista de ids numa chave de `[General]`. O KWin 6.8 guarda a lista em `Order`; versões
/// anteriores usavam `rules` (com `count`), que o KWin novo migra para `Order` ao carregar.
fn kwin_rule_list(text: &str, key: &str) -> Vec<String> {
    kwin_value(text, "General", key)
        .map(|v| {
            v.split(',')
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_string)
                .collect()
        })
        .unwrap_or_default()
}

/// Id do grupo que guarda a regra do app, se houver.
fn kwin_rule_group(text: &str) -> Option<&str> {
    let wanted = format!("wmclass={APP_ID}");
    let mut group = "";
    for line in text.lines().map(str::trim) {
        if let Some(name) = line.strip_prefix('[').and_then(|l| l.strip_suffix(']')) {
            group = name;
        } else if line == wanted && group != "General" {
            return Some(group);
        }
    }
    None
}

/// Situação da regra do app num `kwinrulesrc` (texto do arquivo).
fn parse_kwin_rule(text: &str) -> KwinRule {
    match kwin_rule_group(text) {
        None => KwinRule::Missing,
        Some(id)
            if ["Order", "rules"]
                .iter()
                .any(|key| kwin_rule_list(text, key).iter().any(|r| r == id)) =>
        {
            KwinRule::Active
        }
        Some(id) => KwinRule::Unregistered(id.to_string()),
    }
}

/// Regra de janela do KWin (KDE Wayland) que lembra posição, tamanho e maximização do GT Files.
/// No Wayland o app não pode posicionar a própria janela; o compositor pode, com esta regra.
pub fn kwin_rule_state() -> KwinRule {
    std::fs::read_to_string(kwinrules_path())
        .map(|s| parse_kwin_rule(&s))
        .unwrap_or(KwinRule::Missing)
}

/// A sessão atual é o KDE Plasma? As regras de janela são do KWin.
pub fn is_kde() -> bool {
    std::env::var("XDG_CURRENT_DESKTOP")
        .is_ok_and(|d| d.split(':').any(|p| p.eq_ignore_ascii_case("KDE")))
        || std::env::var_os("KDE_FULL_SESSION").is_some()
}

/// Grava (ou conserta) a regra no `kwinrulesrc`, sem avisar o KWin. A regra cuida só da posição
/// e da maximização: o tamanho é guardado pelo próprio app, que o pede ao abrir a janela (no
/// Wayland vale o tamanho pedido pelo app, não o da regra).
fn write_kwin_rule(title_prefix: &str, x: i32, y: i32) -> Result<(), String> {
    if !has_command("kwriteconfig6") {
        return Err(t!(
            "O comando kwriteconfig6 (KDE Plasma 6) não foi encontrado.",
            "The kwriteconfig6 command (KDE Plasma 6) was not found."
        )
        .into());
    }
    let text = std::fs::read_to_string(kwinrules_path()).unwrap_or_default();
    let id = match kwin_rule_group(&text) {
        Some(id) => id.to_string(),
        None => new_rule(x, y)?,
    };
    // Só a janela principal: as de Propriedades têm a mesma classe, mas outro título.
    if kwin_value(&text, &id, "titlematch").is_none() {
        set(&id, "title", title_prefix)?;
        set(&id, "titlematch", "2")?;
    }
    if parse_kwin_rule(&text) == KwinRule::Active {
        return Ok(());
    }
    register_rule(&text, id)
}

/// Uma chave do `kwinrulesrc`, gravada com a ferramenta do próprio KDE.
fn set(group: &str, key: &str, val: &str) -> Result<(), String> {
    let ok = Command::new("kwriteconfig6")
        .args([
            "--file",
            "kwinrulesrc",
            "--group",
            group,
            "--key",
            key,
            "--",
            val,
        ])
        .status()
        .map(|s| s.success())
        .unwrap_or(false);
    if ok {
        Ok(())
    } else {
        Err(tf!(
            "Falha ao gravar “{key}” na regra do KWin.",
            "Failed to write “{key}” to the KWin rule."
        ))
    }
}

/// Cria o grupo da regra e devolve o id dele.
fn new_rule(x: i32, y: i32) -> Result<String, String> {
    let id = uuid::Uuid::new_v4().to_string();
    set(
        &id,
        "Description",
        t!("GT Files — lembrar posição", "GT Files — remember position"),
    )?;
    set(&id, "wmclass", APP_ID)?;
    set(&id, "wmclassmatch", "1")?;
    set(&id, "wmclasscomplete", "false")?;
    set(&id, "types", "1")?;
    set(&id, "position", &format!("{x},{y}"))?;
    set(&id, "positionrule", "4")?;
    set(&id, "maximizehoriz", "false")?;
    set(&id, "maximizehorizrule", "4")?;
    set(&id, "maximizevert", "false")?;
    set(&id, "maximizevertrule", "4")?;
    Ok(id)
}

/// Registra o id sem perder as regras que já existem.
fn register_rule(text: &str, id: String) -> Result<(), String> {
    let has_order = kwin_value(text, "General", "Order").is_some();
    let has_rules = kwin_value(text, "General", "rules").is_some();
    let mut order = kwin_rule_list(text, "Order");
    order.push(id.clone());
    set("General", "Order", &order.join(","))?;
    if has_rules || !has_order {
        let mut rules = kwin_rule_list(text, "rules");
        rules.push(id);
        set("General", "rules", &rules.join(","))?;
        set("General", "count", &rules.len().to_string())?;
    }
    Ok(())
}

/// Pede ao KWin para reler as regras. Devolve `false` se nenhum comando de D-Bus funcionou.
fn reload_kwin() -> bool {
    let tries: [(&str, &[&str]); 3] = [
        ("qdbus6", &["org.kde.KWin", "/KWin", "reconfigure"]),
        (
            "busctl",
            &[
                "--user",
                "call",
                "org.kde.KWin",
                "/KWin",
                "org.kde.KWin",
                "reconfigure",
            ],
        ),
        (
            "gdbus",
            &[
                "call",
                "--session",
                "--dest",
                "org.kde.KWin",
                "--object-path",
                "/KWin",
                "--method",
                "org.kde.KWin.reconfigure",
            ],
        ),
    ];
    tries.iter().any(|(cmd, args)| {
        has_command(cmd)
            && Command::new(cmd)
                .args(*args)
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status()
                .is_ok_and(|s| s.success())
    })
}

/// Cria (ou conserta) a regra e avisa o KWin. `Ok(false)` = regra gravada, mas o KWin não pôde
/// ser avisado (vale a partir da próxima sessão).
pub fn create_kwin_rule(title_prefix: &str, x: i32, y: i32) -> Result<bool, String> {
    if !is_kde() {
        return Err(t!(
            "Esta opção usa as regras de janela do KDE Plasma, e a sessão atual não é KDE.",
            "This option uses KDE Plasma window rules, and the current session is not KDE."
        )
        .into());
    }
    write_kwin_rule(title_prefix, x, y)?;
    if kwin_rule_state() != KwinRule::Active {
        return Err(tf!(
            "A regra foi gravada, mas não aparece como ativa em {}.",
            "The rule was written, but it does not show as active in {}.",
            kwinrules_path().display()
        ));
    }
    Ok(reload_kwin())
}

#[cfg(test)]
mod tests {
    use super::*;

    const GROUP: &str =
        "[3c9c]\nDescription=GT Files\nposition=263,203\nwmclass=br.gt.Files\nwmclassmatch=1\n";

    #[test]
    fn regra_listada_em_order_e_ativa() {
        // Formato do KWin 6.8: a lista de regras fica em `[General] Order`.
        let text = format!("{GROUP}\n[General]\nOrder=aaaa,3c9c\n");
        assert_eq!(parse_kwin_rule(&text), KwinRule::Active);
        assert_eq!(
            kwin_rule_list(&text, "Order"),
            vec!["aaaa".to_string(), "3c9c".to_string()]
        );
    }

    #[test]
    fn regra_listada_em_rules_e_ativa() {
        let text = format!("{GROUP}\n[General]\ncount=2\nrules=aaaa,3c9c\n");
        assert_eq!(parse_kwin_rule(&text), KwinRule::Active);
    }

    #[test]
    fn regra_fora_das_listas_nao_e_ativa() {
        let text = format!("{GROUP}\n[General]\nOrder=aaaa\n");
        assert_eq!(
            parse_kwin_rule(&text),
            KwinRule::Unregistered("3c9c".into())
        );
        assert_eq!(
            parse_kwin_rule(GROUP),
            KwinRule::Unregistered("3c9c".into())
        );
    }

    #[test]
    fn sem_regra_do_app() {
        assert_eq!(
            parse_kwin_rule("[General]\nOrder=aaaa\n\n[aaaa]\nwmclass=dolphin\n"),
            KwinRule::Missing
        );
        assert_eq!(parse_kwin_rule(""), KwinRule::Missing);
    }

    #[test]
    fn le_valor_so_do_grupo_pedido() {
        let text = "[a]\ntitlematch=2\n\n[b]\nwmclass=x\n";
        assert_eq!(kwin_value(text, "a", "titlematch"), Some("2"));
        assert_eq!(kwin_value(text, "b", "titlematch"), None);
    }

    /// Grava de verdade com o kwriteconfig6, numa pasta de configuração temporária. Fica fora
    /// da execução normal porque troca `XDG_CONFIG_HOME` do processo:
    /// `cargo test -- --ignored grava_regra --test-threads=1`.
    #[test]
    #[ignore]
    fn grava_regra_em_pasta_temporaria() {
        let dir = std::env::temp_dir().join(format!("gt-kwin-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("kwinrulesrc");
        // SAFETY: teste isolado, executado sozinho (`--test-threads=1`).
        unsafe { std::env::set_var("XDG_CONFIG_HOME", &dir) };

        // Regra ativa de outra versão, sem o filtro de título: só ganha o filtro.
        std::fs::write(&file, format!("{GROUP}\n[General]\nOrder=aaaa,3c9c\n")).unwrap();
        write_kwin_rule("GT Files ·", 10, 20).unwrap();
        let text = std::fs::read_to_string(&file).unwrap();
        println!("{text}");
        assert_eq!(kwin_value(&text, "3c9c", "titlematch"), Some("2"));
        assert_eq!(
            kwin_rule_list(&text, "Order"),
            vec!["aaaa".to_string(), "3c9c".to_string()]
        );
        assert!(kwin_value(&text, "General", "rules").is_none());

        // Grupo fora da lista: entra em `Order` sem tirar a regra que já estava lá.
        std::fs::write(&file, format!("{GROUP}\n[General]\nOrder=aaaa\n")).unwrap();
        write_kwin_rule("GT Files ·", 10, 20).unwrap();
        let text = std::fs::read_to_string(&file).unwrap();
        assert_eq!(
            kwin_rule_list(&text, "Order"),
            vec!["aaaa".to_string(), "3c9c".to_string()]
        );
        assert_eq!(parse_kwin_rule(&text), KwinRule::Active);

        // Arquivo vazio: cria a regra (sem tamanho) e a registra nos dois formatos.
        std::fs::write(&file, "").unwrap();
        write_kwin_rule("GT Files ·", 10, 20).unwrap();
        let text = std::fs::read_to_string(&file).unwrap();
        println!("{text}");
        assert_eq!(parse_kwin_rule(&text), KwinRule::Active);
        assert!(text.contains("position=10,20") && !text.contains("size="));
        assert_eq!(
            kwin_rule_list(&text, "Order"),
            kwin_rule_list(&text, "rules")
        );
        assert_eq!(kwin_value(&text, "General", "count"), Some("1"));
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
