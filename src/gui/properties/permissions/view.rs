//! Edição por conta, entrada octal e revisão do alcance antes de aplicar.
use kit_rune::prelude::*;
use kit_rune::rune::Key;
use kit_rune::rune_kit::{Callout, ControlSize};

use super::{Form, GtApp, PermissionBits, Selection};
use crate::core::models::format_integer;
use crate::gui::controls::checkbox;
use crate::gui::properties::{Properties, divider, heading};

const COL: f32 = 80.0;

fn act(id: u64, update: impl Fn(&mut Form) + 'static) -> impl Fn(&mut GtApp) {
    move |s| {
        if let Some(form) = s.properties.permissions_form(id) {
            update(form)
        }
    }
}

fn letters(mode: PermissionBits) -> String {
    "rwxrwxrwx"
        .chars()
        .enumerate()
        .map(|(i, ch)| {
            let bit = 0o400 >> i;
            if mode.mask & bit == 0 {
                '·'
            } else if mode.value & bit == 0 {
                '-'
            } else {
                ch
            }
        })
        .collect()
}

fn accounts() -> [&'static str; 3] {
    [
        t!("Usuário", "User"),
        t!("Grupo", "Group"),
        t!("Outros", "Others"),
    ]
}

fn actions(folder: bool) -> [&'static str; 3] {
    [
        t!("Leitura", "Read"),
        t!("Gravação", "Write"),
        if folder {
            t!("Entrar", "Enter")
        } else {
            t!("Executar", "Execute")
        },
    ]
}

impl Form {
    pub(in crate::gui::properties) fn body(&self, k: &Kit, id: u64, props: &Properties) -> El {
        let selection = &props.permissions;
        if selection.targets.is_empty() {
            return Callout::warning()
                .title(t!("Permissões indisponíveis", "Permissions unavailable"))
                .description(t!(
                    "Selecione arquivos comuns ou pastas. Links simbólicos e itens especiais são ignorados.",
                    "Select regular files or folders. Symbolic links and special items are skipped."
                ))
                .build(k);
        }
        if self.reviewing {
            return self.review(k, props);
        }
        let mut body = col().w_full().gap(12.0);
        if self.folders.is_some() {
            body = body.child(
                checkbox(k, self.changes.recursive)
                    .label(t!(
                        "Incluir subpastas e arquivos",
                        "Include subfolders and files"
                    ))
                    .wrap()
                    .on_toggle(act(id, Self::toggle_recursive))
                    .build(k)
                    .key("mode-recursive"),
            );
            if self.files.is_some() || self.changes.recursive {
                body = body.child(
                    row().child(
                        SegmentedControl::new(
                            &[t!("Pastas", "Folders"), t!("Arquivos", "Files")],
                            Some(usize::from(!self.folder)),
                        )
                        .label(t!("Permissões por tipo", "Permissions by type"))
                        .as_tabs()
                        .fit()
                        .on_pick(move |s: &mut GtApp, i, _| {
                            if let Some(form) = s.properties.permissions_form(id) {
                                form.folder = i == 0;
                                form.sync_octal();
                            }
                        })
                        .build(k),
                    ),
                );
            }
        }
        let mode = self.displayed();
        body = body
            .child(self.matrix(k, id, selection, mode))
            .child(self.numeric(k, id, mode))
            .child(self.presets(k, id, mode));
        if mode.mask != 0o777 || self.changes.recursive {
            body = body.child(
                text(t!(
                    "Clique para permitir, remover ou manter (−) a permissão de cada item.",
                    "Click to grant, remove or keep (−) each item's permission."
                ))
                .font(k.ty.small)
                .color(k.c.text_muted)
                .wrap(),
            );
        }
        if props.count > selection.targets.len() {
            body = body.child(skipped(k, props.count - selection.targets.len()));
        }
        body
    }

    fn matrix(&self, k: &Kit, id: u64, selection: &Selection, mode: PermissionBits) -> El {
        let actions = actions(self.folder);
        let header = |s: &'static str| text(s).font(k.ty.small).color(k.c.text_muted);
        let headings = row()
            .w_full()
            .items_center()
            .child(header(t!("Acesso", "Access")).grow(1.0))
            .children(actions.map(|label| row().w(COL).justify_center().child(header(label))));
        let mut matrix = col()
            .w_full()
            .px(12.0)
            .py(12.0)
            .gap(8.0)
            .radius(10.0)
            .border(1.0, k.c.border_muted)
            .child(headings);
        let identities = if self.changes.recursive {
            [
                t!("Dono de cada item", "Each item's owner"),
                t!("Grupo de cada item", "Each item's group"),
                t!("Demais usuários", "Everyone else"),
            ]
        } else {
            [
                selection.user.as_str(),
                selection.group.as_str(),
                t!("Demais usuários", "Everyone else"),
            ]
        };
        for (i, name) in accounts().into_iter().enumerate() {
            let account = col()
                .grow(1.0)
                .min_w(0.0)
                .child(text(name).font(k.ty.ui_medium))
                .child(
                    text(identities[i])
                        .font(k.ty.small)
                        .color(k.c.text_muted)
                        .truncate(),
                );
            let mut line = row().w_full().items_center().child(account);
            for (j, action) in actions.iter().enumerate() {
                let bit = 0o400 >> (i * 3 + j);
                let who = ["user", "group", "other"][i];
                let what = ["read", "write", "execute"][j];
                let check = checkbox(k, mode.value & bit != 0)
                    .label(format!("{name} · {action}"))
                    .hide_label()
                    .indeterminate(mode.mask & bit == 0)
                    .on_toggle(act(id, move |form| form.toggle(bit)))
                    .build(k)
                    .px(10.0)
                    .py(7.0)
                    .key(format!("mode-{who}-{what}"));
                line = line.child(row().w(COL).center().child(check));
            }
            matrix = matrix.child(divider(k)).child(line);
        }
        matrix
    }

    fn numeric(&self, k: &Kit, id: u64, mode: PermissionBits) -> El {
        let label = t!("Modo octal", "Octal mode");
        let input = TextInput::new(&self.octal)
            .label(label)
            .placeholder("···")
            .width(None)
            .invalid(self.invalid)
            .on_edit_opt(move |s: &mut GtApp| Some(&mut s.properties.permissions_form(id)?.octal))
            .on_change(move |s: &mut GtApp, _: &mut Tx| {
                if let Some(form) = s.properties.permissions_form(id) {
                    form.type_octal();
                }
            })
            .on_key_preview(move |s: &mut GtApp, ev, _| {
                if ev.key != Key::Escape {
                    return false;
                }
                if let Some(form) = s.properties.permissions_form(id) {
                    form.sync_octal();
                }
                s.properties.focus_window(id);
                true
            })
            .build(k)
            .key("mode-octal")
            .w(80.0);
        col()
            .w_full()
            .gap(4.0)
            .child(
                row()
                    .w_full()
                    .items_center()
                    .gap(12.0)
                    .child(text(label).font(k.ty.ui_medium))
                    .child(input)
                    .child(
                        text(letters(mode))
                            .font(k.ty.mono)
                            .color(k.c.text_muted)
                            .key("mode-symbolic"),
                    ),
            )
            .children(self.invalid.then(|| {
                text(t!(
                    "Digite três dígitos de 0 a 7.",
                    "Enter three digits from 0 to 7."
                ))
                .font(k.ty.small)
                .color(k.c.danger.fg)
                .role("alert")
                .key("mode-error")
            }))
    }

    fn presets(&self, k: &Kit, id: u64, mode: PermissionBits) -> El {
        let presets = [
            ("private", t!("Privado", "Private"), 0o700, 0o600),
            ("group", t!("Grupo", "Group"), 0o770, 0o660),
            ("public", t!("Leitura pública", "Public read"), 0o755, 0o644),
        ];
        row()
            .w_full()
            .gaps(8.0, 8.0)
            .flex_wrap()
            .children(presets.map(|(key, title, dirs, files)| {
                let value = if self.folder { dirs } else { files };
                Button::new(format!("{title}  {value:o}"))
                    .control_size(ControlSize::Small)
                    .pressed(mode.mask == 0o777 && mode.value == value)
                    .on_press(act(id, move |form| form.set_mode(value)))
                    .build(k)
                    .key(format!("mode-{key}"))
            }))
    }

    fn scope(&self) -> &'static str {
        match (
            self.changes.recursive,
            self.changes.folders.mask != 0,
            self.changes.files.mask != 0,
        ) {
            (true, true, true) => t!(
                "Inclui a seleção, as subpastas e os arquivos internos.",
                "Includes the selection, subfolders and files inside."
            ),
            (true, true, false) => t!(
                "Somente as pastas selecionadas e suas subpastas.",
                "Only selected folders and their subfolders."
            ),
            (true, false, true) => t!(
                "Somente arquivos, incluindo os que estão nas pastas e subpastas selecionadas.",
                "Only files, including those inside selected folders and their subfolders."
            ),
            (false, true, false) => t!("Somente as pastas selecionadas.", "Only selected folders."),
            (false, false, true) => t!("Somente os arquivos selecionados.", "Only selected files."),
            _ => t!("Somente os itens selecionados.", "Only the selected items."),
        }
    }

    fn review(&self, k: &Kit, props: &Properties) -> El {
        let count = props.permissions.targets.len();
        let mut body = col()
            .w_full()
            .gap(8.0)
            .child(heading(t!("Revisar alterações", "Review changes")))
            .child(text(self.scope()).font(k.ty.ui).wrap());
        if count == 1 {
            body = body.child(
                text(props.permissions.targets[0].path.to_string_lossy().as_ref())
                    .font(k.ty.small)
                    .color(k.c.text_muted)
                    .wrap_anywhere(),
            );
        }
        for (folder, rule) in [(true, self.changes.folders), (false, self.changes.files)] {
            if rule.mask == 0 {
                continue;
            }
            let title = if folder {
                t!("Pastas", "Folders")
            } else {
                t!("Arquivos", "Files")
            };
            let mode = if rule.mask == 0o777 {
                format!("{:03o}  {}", rule.value, letters(rule))
            } else {
                letters(rule)
            };
            let mut card = col()
                .w_full()
                .gap(6.0)
                .px(12.0)
                .py(8.0)
                .radius(10.0)
                .border(1.0, k.c.border_muted)
                .child(
                    row()
                        .items_center()
                        .gap(12.0)
                        .child(text(title).font(k.ty.ui_medium))
                        .child(text(mode).font(k.ty.mono)),
                );
            for (i, account) in accounts().into_iter().enumerate() {
                let mut edits = Vec::new();
                for (j, action) in actions(folder).into_iter().enumerate() {
                    let bit = 0o400 >> (i * 3 + j);
                    if rule.mask & bit != 0 {
                        let mark = if rule.value & bit != 0 { "+" } else { "−" };
                        edits.push(format!("{mark} {action}"));
                    }
                }
                if !edits.is_empty() {
                    card = card.child(
                        row()
                            .w_full()
                            .items_start()
                            .gap(8.0)
                            .child(text(account).w(84.0).font(k.ty.small).color(k.c.text_muted))
                            .child(
                                text(edits.join("   "))
                                    .grow(1.0)
                                    .min_w(0.0)
                                    .font(k.ty.small)
                                    .wrap(),
                            ),
                    );
                }
            }
            body = body.child(card);
        }
        if props.count > count {
            body = body.child(skipped(k, props.count - count));
        }
        let folders = self.changes.folders;
        if folders.mask & !folders.value & 0o100 != 0 {
            body = body.child(
                text(t!(
                    "O dono perderá a permissão de entrar nas pastas afetadas.",
                    "The owner will lose permission to enter affected folders."
                ))
                .font(k.ty.ui_medium)
                .color(k.c.danger.fg)
                .wrap()
                .role("alert")
                .key("mode-lockout"),
            );
        }
        body.child(
            text(t!(
                "+ permite, − remove. As demais permissões são mantidas.",
                "+ grants, − removes. Other permissions stay unchanged."
            )).font(k.ty.small).wrap(),
        )
        .child(
            Callout::warning()
                .title(t!(
                    "Esta alteração não pode ser desfeita com Ctrl+Z",
                    "Ctrl+Z cannot undo this change"
                ))
                .description(t!(
                    "Links simbólicos são ignorados. Cancelar interrompe o trabalho e mantém as alterações já aplicadas.",
                    "Symbolic links are skipped. Canceling stops the job and keeps changes already applied."
                )).build(k),
        )
    }

    pub(in crate::gui::properties) fn footer(&self, k: &Kit, id: u64) -> Vec<El> {
        if self.folders.is_none() && self.files.is_none() {
            return vec![];
        }
        if self.reviewing {
            return vec![
                Button::new(t!("Voltar", "Back"))
                    .on_press(act(id, |form| form.reviewing = false))
                    .build(k)
                    .key("mode-back"),
                primary(k, t!("Aplicar", "Apply"))
                    .on_press(move |s: &mut GtApp| s.apply_permissions(id))
                    .build(k)
                    .key("mode-apply"),
            ];
        }
        vec![
            Button::new(t!("Limpar alterações", "Reset changes"))
                .disabled(!self.invalid && self.changes.files.mask | self.changes.folders.mask == 0)
                .on_press(act(id, Self::reset))
                .build(k)
                .key("mode-reset"),
            primary(k, t!("Revisar alterações", "Review changes"))
                .disabled(!self.has_changes())
                .on_press(act(id, |form| form.reviewing = form.has_changes()))
                .build(k)
                .key("mode-review"),
        ]
    }
}

fn skipped(k: &Kit, count: usize) -> El {
    text(tf!(
        "{} item(ns) indisponível(is) ou ignorado(s).",
        "{} unavailable or skipped item(s).",
        format_integer(count as u64)
    ))
    .font(k.ty.small)
    .color(k.c.warning.fg)
    .wrap()
    .role("status")
}
