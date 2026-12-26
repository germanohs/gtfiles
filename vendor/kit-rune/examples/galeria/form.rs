//! Formulário completo: cada tipo de campo, erro ao lado do campo e aviso ao salvar.

use kit_rune::prelude::*;
use kit_rune::rune_kit::{
    Checkbox, DateFieldState, DateValue, NumberField, NumberFieldState, RadioGroup, RadioItem,
    Select, SelectOption, SelectState, Slider, Switch, TextArea,
};

use crate::Gallery;

const REPEAT: [(&str, &str); 3] = [
    ("daily", "Todo dia"),
    ("weekly", "Toda semana"),
    ("monthly", "Todo mês"),
];
const TARGETS: [(&str, &str); 3] = [
    ("Disco local", "Mais rápido, no mesmo computador"),
    ("Servidor da rede", "Fica fora deste computador"),
    ("Nuvem", "Precisa de internet durante a cópia"),
];

pub struct Form {
    pub name: TextEdit,
    pub email: TextEdit,
    notes: TextEdit,
    repeat: String,
    repeat_open: SelectState,
    start: DateFieldState,
    keep: NumberFieldState,
    pub target: usize,
    pub compress: bool,
    only_failures: bool,
    limit: f32,
    /// A pessoa já tentou salvar: a partir daí os erros aparecem e somem enquanto ela digita.
    pub tried: bool,
}

impl Default for Form {
    fn default() -> Self {
        Form {
            name: TextEdit::default(),
            email: TextEdit::default(),
            notes: TextEdit::default(),
            repeat: "daily".into(),
            repeat_open: SelectState::new(),
            start: DateFieldState::new(DateValue::new(2027, 1, 4)),
            keep: NumberFieldState::new(Some(30.0)),
            target: 0,
            compress: true,
            only_failures: false,
            limit: 0.4,
            tried: false,
        }
    }
}

impl Form {
    pub fn name_error(&self) -> Option<&'static str> {
        self.name
            .text
            .trim()
            .is_empty()
            .then_some("Dê um nome à tarefa")
    }

    pub fn email_error(&self) -> Option<&'static str> {
        let valid = self
            .email
            .text
            .trim()
            .split_once('@')
            .is_some_and(|(user, host)| {
                !user.is_empty()
                    && host.contains('.')
                    && !host.starts_with('.')
                    && !host.ends_with('.')
                    && !host.contains(['@', ' '])
            });
        (!valid).then_some("Escreva um e-mail como nome@empresa.com")
    }
}

impl Gallery {
    pub fn form(&self, k: &Kit, layer: &mut Vec<El>) -> Page {
        let f = &self.form;
        let shown = |error: Option<&'static str>| error.filter(|_| f.tried);
        let (name_error, email_error) = (shown(f.name_error()), shown(f.email_error()));

        let name = TextInput::new(&f.name)
            .label("Nome da tarefa")
            .placeholder("Ex.: Backup dos documentos")
            .invalid(name_error.is_some())
            .width(None)
            .on_edit(|s: &mut Gallery| &mut s.form.name)
            .on_submit(Gallery::save_task)
            .build(k)
            .key("task-name");
        let email = TextInput::new(&f.email)
            .label("E-mail para avisos")
            .placeholder("nome@empresa.com")
            .invalid(email_error.is_some())
            .width(None)
            .on_edit(|s: &mut Gallery| &mut s.form.email)
            .on_submit(Gallery::save_task)
            .build(k)
            .key("task-email");
        let repeat = Select::options(
            "repeat",
            REPEAT.map(|(id, label)| SelectOption::new(id, label)),
        )
        .label("Repetição")
        .current(Some(&f.repeat))
        .open_state(&f.repeat_open, |s: &mut Gallery| &mut s.form.repeat_open)
        .on_choose(|s: &mut Gallery, id, _| s.form.repeat = id.to_owned());
        let start = date_field(&f.start)
            .label("Primeira execução")
            .on_edit(|s: &mut Gallery| &mut s.form.start)
            .build(k, layer);
        let keep = NumberField::new(&f.keep)
            .label("Guardar cópias por")
            .range(1.0..=365.0)
            .step(1.0)
            .integer()
            .suffix("dias")
            .stepper(true)
            .width(None)
            .on_edit(|s: &mut Gallery| &mut s.form.keep)
            .build(k);
        let notes = TextArea::new(&f.notes)
            .label("Observações")
            .placeholder("O que esta tarefa copia e por quê")
            .rows(3)
            .return_inserts_newline(true)
            .width(None)
            .on_edit(|s: &mut Gallery| &mut s.form.notes)
            .build(k);

        let data = card(k, "Tarefa", "")
            .gap(16.0)
            .child(
                Field::new()
                    .label("Nome da tarefa")
                    .error_opt(name_error)
                    .control(name)
                    .build(k),
            )
            .child(
                Field::new()
                    .label("E-mail para avisos")
                    .error_opt(email_error)
                    .control(email)
                    .build(k),
            )
            .child(
                grid(180.0)
                    .child(
                        Field::new()
                            .label("Repetição")
                            .control(select_field(repeat, k, layer))
                            .build(k),
                    )
                    .child(
                        Field::new()
                            .label("Primeira execução")
                            .control(start)
                            .build(k),
                    )
                    .child(
                        Field::new()
                            .label("Guardar cópias por")
                            .control(keep)
                            .build(k),
                    ),
            )
            .child(Field::new().label("Observações").control(notes).build(k));

        let targets = TARGETS.iter().enumerate().fold(
            RadioGroup::new().label("Destino").hide_label(),
            |group, (i, (label, hint))| {
                group.item(
                    RadioItem::new(*label, f.target == i)
                        .description(*hint)
                        .on_select(move |s: &mut Gallery| s.form.target = i),
                )
            },
        );
        let speed = (f.limit * 200.0).round().max(1.0);
        let limit = Slider::new("limit", f.limit)
            .label("Limite de velocidade")
            .hide_label()
            .value_text(format!("{speed} MB/s"))
            .fill()
            .on_change(|s: &mut Gallery, v, _| s.form.limit = v)
            .build(k);
        let compress = Switch::new(f.compress)
            .label("Compactar os arquivos")
            .hide_label()
            .on_toggle(|s: &mut Gallery| s.form.compress = !s.form.compress)
            .build(k);
        let options = card(k, "Cópia", "")
            .gap(16.0)
            .child(
                Field::new()
                    .label("Destino")
                    .control(targets.build(k))
                    .build(k),
            )
            .child(setting(
                k,
                "Compactar os arquivos",
                "Ocupa menos espaço e demora um pouco mais",
                compress,
            ))
            .child(
                Checkbox::new(f.only_failures)
                    .label("Avisar só quando falhar")
                    .on_toggle(|s: &mut Gallery| s.form.only_failures = !s.form.only_failures)
                    .build(k),
            )
            .child(
                col()
                    .gap(8.0)
                    .child(
                        row()
                            .justify_between()
                            .items_baseline()
                            .child(text("Limite de velocidade").font(k.ty.ui_medium))
                            .child(text(format!("{speed} MB/s")).color(k.c.text_muted)),
                    )
                    .child(limit),
            );

        Page::new("Nova tarefa")
            .subtitle("Agende uma cópia de segurança")
            .action(
                Button::new("Limpar")
                    .on_press(|s: &mut Gallery| s.form = Form::default())
                    .build(k)
                    .key("reset"),
            )
            .action(
                primary(k, "Salvar tarefa")
                    .icon(&icon::CHECK)
                    .on_press(Gallery::save_task)
                    .build(k)
                    .key("save"),
            )
            .child(
                row()
                    .w_full()
                    .gap(16.0)
                    .flex_wrap()
                    .items_start()
                    .child(data.grow(3.0).min_w(340.0))
                    .child(options.grow(2.0).min_w(300.0)),
            )
    }

    fn save_task(&mut self, tx: &mut Tx) {
        self.form.tried = true;
        if self.form.name_error().is_some() {
            tx.focus("task-name", true);
        } else if self.form.email_error().is_some() {
            tx.focus("task-email", true);
        } else {
            let name = std::mem::take(&mut self.form).name.text.clone();
            tx.focus("task-name", true);
            self.ui
                .notify(Notice::success("Tarefa salva").detail(name), tx);
        }
    }
}
