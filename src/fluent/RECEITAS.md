# Receitas do kit Fluent

Exemplos prontos para as telas mais comuns. Todos compilam com o kit desta pasta e egui 0.37.
Supõem `use eframe::egui;` e `use fluent::*;` (dentro do crate: `use crate::fluent::*;`).
Copie a receita, troque os nomes e os dados; as regras de quando usar cada controle estão na
skill `design-app-linux`. Os textos estão só em português para facilitar a leitura; num app de
verdade, todo texto visível passa por `t("...", "...")` (seção Idiomas da skill).

Índice: [Barra de comandos](#barra-de-comandos) · [Formulário](#formulário) ·
[Lista com busca](#lista-com-busca) · [Tabela](#tabela) · [Diálogos](#diálogos) ·
[Trabalho em segundo plano](#trabalho-em-segundo-plano) · [Valor que muda sozinho](#valor-que-muda-sozinho) ·
[Página de configurações](#página-de-configurações) · [Guardar configurações](#guardar-configurações) ·
[Grade de cards](#grade-de-cards) · [Gráficos](#gráficos)

## Barra de comandos

Ação principal em destaque, ações que dependem da seleção sempre visíveis (desabilitadas quando
não há seleção) e o resto num menu. `enabled_if` funciona no meio da linha; `ui.add_enabled_ui`
abriria um bloco que não entra na quebra do `horizontal_wrapped` (no fim da linha o botão ficaria
espremido em vez de descer). O `info_bar` com o resultado de uma ação vai logo abaixo desta
barra, nunca acima: assim ele não empurra o botão que acabou de ser clicado.

```rust
fn barra_de_comandos(ui: &mut egui::Ui, selecionado: Option<usize>, log: &mut String) {
    ui.horizontal_wrapped(|ui| {
        if button(ui, BtnKind::Accent, Some(icon::PLUS), "Novo").clicked() {
            *log = "novo".into();
        }
        let tem = selecionado.is_some();
        if enabled_if(ui, tem, |ui| button(ui, BtnKind::Standard, Some(icon::PENCIL_SIMPLE), "Editar")).clicked() {
            *log = "editar".into();
        }
        if enabled_if(ui, tem, |ui| button(ui, BtnKind::Standard, Some(icon::TRASH), "Excluir")).clicked() {
            *log = "excluir".into();
        }
        let mais = icon_button(ui, icon::DOTS_THREE, "Mais ações");
        menu(&mais, |ui| {
            if menu_item(ui, Some(icon::COPY), "Duplicar", "Ctrl+D").clicked() {
                *log = "duplicar".into();
            }
            divider(ui);
            if menu_item(ui, Some(icon::EXPORT), "Exportar…", "").clicked() {
                *log = "exportar".into();
            }
        });
    });
    // Atalho mostrado no menu tem de existir de verdade. Ctrl+C, Ctrl+X e Ctrl+V são exceção:
    // o eframe não os entrega como tecla, e sim como `egui::Event::Copy`, `Cut` e `Paste`.
    let duplicar = egui::KeyboardShortcut::new(egui::Modifiers::CTRL, egui::Key::D);
    if selecionado.is_some() && ui.input_mut(|i| i.consume_shortcut(&duplicar)) {
        *log = "duplicar".into();
    }
}
```

## Formulário

Rótulo em cima do campo, erro de validação logo abaixo do campo (nunca em diálogo), botões no
fim com o principal primeiro. Larguras de campo são constantes da tela, na grade de 4 px; os
controles do kit já encolhem sozinhos se a janela for mais estreita.

```rust
struct Perfil {
    nome: String,
    senha: String,
    energia: usize,
    limite_cpu: f64,
}

/// Devolve `true` no frame em que o usuário salva.
fn formulario(ui: &mut egui::Ui, p: &mut Perfil) -> bool {
    const CAMPO_W: f32 = 320.0;
    ui.label(body("Nome"));
    text_box(ui, &mut p.nome, "Ex.: Servidor de testes", CAMPO_W);
    let nome_ok = !p.nome.trim().is_empty();
    if !nome_ok {
        ui.label(caption("Informe um nome.").color(pal().critical));
    }
    ui.add_space(SP_XS);
    ui.label(body("Senha"));
    let largura = CAMPO_W.min(ui.available_width());
    text_field(ui, egui::TextEdit::singleline(&mut p.senha).password(true).desired_width(largura));
    ui.add_space(SP_XS);
    ui.label(body("Perfil de energia"));
    combo_box(ui, "energia", &mut p.energia, &["Economia", "Equilibrado", "Desempenho"], CAMPO_W);
    ui.add_space(SP_XS);
    ui.label(body("Limite de CPU (%)"));
    number_box(ui, "limite_cpu", &mut p.limite_cpu, 5.0..=100.0, 5.0, 160.0);
    ui.add_space(SP_L);
    ui.horizontal(|ui| {
        let salvar = enabled_if(ui, nome_ok, |ui| button(ui, BtnKind::Accent, None, "Salvar")).clicked();
        button(ui, BtnKind::Standard, None, "Cancelar");
        salvar
    })
    .inner
}
```

## Lista com busca

O filtro roda uma vez, 200 ms depois da última tecla, e o resultado fica guardado: o frame só
desenha. `list_view` monta apenas as linhas visíveis. Use dentro de `page_fixed` (a lista tem a
própria rolagem).

```rust
struct Busca {
    texto: String,
    mudou_em: Option<f64>,
    visiveis: Vec<usize>, // índices filtrados: recalculados só quando o texto ou os dados mudam
    selecionado: Option<usize>,
}

impl Busca {
    fn new(itens: &[String]) -> Self {
        Self { texto: String::new(), mudou_em: None, visiveis: (0..itens.len()).collect(), selecionado: None }
    }

    /// Chame também sempre que `itens` mudar (recarga, inclusão, exclusão).
    fn refiltrar(&mut self, itens: &[String]) {
        let q = self.texto.trim().to_lowercase();
        self.visiveis = (0..itens.len()).filter(|&i| q.is_empty() || itens[i].to_lowercase().contains(&q)).collect();
        if self.selecionado.is_some_and(|s| !self.visiveis.contains(&s)) {
            self.selecionado = None;
        }
    }

    fn ui(&mut self, ui: &mut egui::Ui, itens: &[String]) {
        let agora = ui.input(|i| i.time);
        if search_box(ui, &mut self.texto, "Filtrar", 260.0).changed() {
            self.mudou_em = Some(agora);
        }
        if let Some(t) = self.mudou_em {
            let falta = t + 0.2 - agora;
            if falta <= 0.0 {
                self.mudou_em = None;
                self.refiltrar(itens);
            } else {
                ui.ctx().request_repaint_after(std::time::Duration::from_secs_f64(falta));
            }
        }
        if self.visiveis.is_empty() {
            // Estado vazio: uma frase (e um botão, se houver o que fazer), nunca uma área em branco.
            ui.add_space(SP_XL);
            ui.label(body("Nenhum item encontrado."));
            return;
        }
        list_view(ui, "itens", self.visiveis.len(), |ui, linha| {
            // `get`: os dados podem ter encolhido depois do último filtro.
            let Some(&i) = self.visiveis.get(linha) else { return };
            let Some(nome) = itens.get(i) else { return };
            if list_item(ui, self.selecionado == Some(i), Some(icon::FILE), nome).clicked() {
                self.selecionado = Some(i);
            }
        });
    }
}
```

## Tabela

Precisa de `egui_extras = { version = "0.37", default-features = false }`. `rows` também
virtualiza. Uma coluna de texto absorve a sobra (`remainder` + `clip` + `Label::truncate`); as
outras têm largura fixa, e as secundárias somem quando a largura não dá. Números são formatados
só nas linhas visíveis, com `number_fixed` (mesma vírgula decimal do NumberBox). O clique
seleciona, o botão direito seleciona e abre o menu, e as setas andam pela tabela quando nenhum
campo está com o foco do teclado. Use dentro de `page_fixed`.

```rust
fn tabela(ui: &mut egui::Ui, linhas: &[(String, f32, u32)], selecionada: &mut Option<usize>, rolar_para: Option<usize>) {
    use egui_extras::{Column, TableBuilder};
    const COL_NUM_W: f32 = 96.0;
    const NOME_MIN_W: f32 = 160.0;
    // Depois de filtrar ou de mudar a seleção por código, traga a linha para o meio da vista.
    let mut rolar = rolar_para.map(|i| (i, Some(egui::Align::Center)));
    // Setas: só com o teclado livre (nenhum campo com foco, nenhum diálogo ou menu aberto).
    let livre = ui.memory(|m| m.focused().is_none() && m.top_modal_layer().is_none()) && !egui::Popup::is_any_open(ui.ctx());
    let passo = ui.input(|i| i.key_pressed(egui::Key::ArrowDown) as i32 - i.key_pressed(egui::Key::ArrowUp) as i32);
    if livre && passo != 0 && !linhas.is_empty() {
        let atual = selecionada.map_or(if passo > 0 { -1 } else { linhas.len() as i32 }, |i| i as i32);
        let nova = (atual + passo).clamp(0, linhas.len() as i32 - 1) as usize;
        *selecionada = Some(nova);
        rolar = Some((nova, None)); // `None`: rola só o necessário para a linha aparecer
    }
    // Em janela estreita a coluna secundária some, em vez de ser cortada.
    let mostra_memoria = ui.available_width() >= NOME_MIN_W + 2.0 * COL_NUM_W + SP_XL;
    // `scope`: `list_style` muda o estilo do resto do `ui`.
    ui.scope(|ui| {
        list_style(ui);
        // `Sense::CLICK`, sem foco: com `Sense::click()` cada célula viraria uma parada de Tab.
        let mut tabela = TableBuilder::new(ui)
            .sense(egui::Sense::CLICK)
            .cell_layout(egui::Layout::left_to_right(egui::Align::Center))
            .column(Column::remainder().at_least(NOME_MIN_W).clip(true))
            .column(Column::exact(COL_NUM_W));
        if mostra_memoria {
            tabela = tabela.column(Column::exact(COL_NUM_W));
        }
        if let Some((i, alinhamento)) = rolar {
            tabela = tabela.scroll_to_row(i, alinhamento);
        }
        tabela
            .header(CONTROL_H, |mut cabecalho| {
                cabecalho.col(|ui| {
                    row_lead(ui, false);
                    ui.label(caption("Nome"));
                });
                cabecalho.col(|ui| {
                    ui.label(caption("CPU"));
                });
                if mostra_memoria {
                    cabecalho.col(|ui| {
                        ui.label(caption("Memória"));
                    });
                }
            })
            .body(|corpo| {
                corpo.rows(ITEM_H, linhas.len(), |mut linha| {
                    let i = linha.index();
                    let (nome, cpu, mem) = &linhas[i];
                    let sel = *selecionada == Some(i);
                    linha.set_selected(sel);
                    linha.col(|ui| {
                        row_lead(ui, sel); // recuo de 12 px e a pílula de seleção
                        ui.add(egui::Label::new(nome).truncate());
                    });
                    linha.col(|ui| {
                        ui.label(format!("{}%", number_fixed(f64::from(*cpu), 1)));
                    });
                    if mostra_memoria {
                        linha.col(|ui| {
                            ui.label(format!("{mem} MB"));
                        });
                    }
                    let resp = linha.response();
                    // O botão direito também seleciona: o menu age sobre a linha clicada.
                    if resp.clicked() || resp.secondary_clicked() {
                        *selecionada = Some(i);
                    }
                    context_menu(&resp, |ui| {
                        if menu_item(ui, Some(icon::COPY), "Copiar nome", "").clicked() {
                            ui.ctx().copy_text(nome.clone());
                        }
                    });
                });
            });
    });
}
```

## Diálogos

Chame todo frame enquanto estiver aberto, depois de `content_layer`. O sexto argumento é o
botão padrão (fica em destaque e responde ao Enter): em ação destrutiva é a saída segura.
Esc devolve `Close`; clique fora não fecha.

```rust
/// Devolve `true` no frame em que o usuário confirma.
fn confirmar_exclusao(ctx: &egui::Context, aberto: &mut bool, nome: &str) -> bool {
    if !*aberto {
        return false;
    }
    let resposta = content_dialog(ctx, "Excluir o perfil?", Some("Excluir"), None, "Cancelar", DialogResult::Close, |ui| {
        ui.label(body(format!("O perfil “{nome}” será removido deste computador. Esta ação não pode ser desfeita.")));
    });
    if resposta.is_some() {
        *aberto = false;
    }
    resposta == Some(DialogResult::Primary)
}
```

Diálogo com campo: o TextBox recebe o foco ao abrir e o Enter aciona o botão padrão.

```rust
#[derive(Default)]
struct Renomear {
    aberto: bool,
    focar: bool,
    texto: String,
}

impl Renomear {
    fn abrir(&mut self, atual: &str) {
        *self = Self { aberto: true, focar: true, texto: atual.to_owned() };
    }

    /// Devolve o novo nome no frame em que o usuário salva.
    fn ui(&mut self, ctx: &egui::Context) -> Option<String> {
        if !self.aberto {
            return None;
        }
        let resposta = content_dialog(ctx, "Renomear perfil", Some("Salvar"), None, "Cancelar", DialogResult::Primary, |ui| {
            ui.label(body("Nome"));
            let campo = text_box(ui, &mut self.texto, "Nome do perfil", f32::INFINITY);
            if std::mem::take(&mut self.focar) {
                campo.request_focus();
            }
        })?;
        self.aberto = false;
        let nome = self.texto.trim();
        (resposta == DialogResult::Primary && !nome.is_empty()).then(|| nome.to_owned())
    }
}
```

## Trabalho em segundo plano

Tudo que demora (disco, rede, processo, cálculo) roda numa thread; o resultado volta por canal.
A thread acorda a interface com `request_repaint`, e a falha vira um `info_bar`, não um pânico
nem uma tela "carregando" para sempre.

```rust
enum Msg {
    Progresso(f32),
    Fim(Result<Vec<String>, String>),
}

#[derive(Default)]
struct Carga {
    rx: Option<std::sync::mpsc::Receiver<Msg>>,
    progresso: Option<f32>,
    itens: Vec<String>,
    erro: Option<String>,
}

impl Carga {
    fn iniciar(&mut self, ctx: &egui::Context) {
        let (tx, rx) = std::sync::mpsc::channel();
        let ctx = ctx.clone(); // Context é barato de clonar e pode ir para outra thread
        std::thread::spawn(move || {
            let mut itens = Vec::new();
            for passo in 0..20 {
                itens.push(format!("Item {passo}")); // aqui entra o trabalho de verdade
                let _ = tx.send(Msg::Progresso((passo + 1) as f32 / 20.0));
                ctx.request_repaint(); // a interface dorme quando nada muda: é preciso acordá-la
            }
            let _ = tx.send(Msg::Fim(Ok(itens))); // em caso de falha: Msg::Fim(Err(e.to_string()))
            ctx.request_repaint();
        });
        self.rx = Some(rx);
        self.progresso = Some(0.0);
        self.erro = None;
    }

    /// Chame no início de cada frame (em `App::logic`). Nunca bloqueia.
    fn receber(&mut self) {
        use std::sync::mpsc::TryRecvError;
        let Some(rx) = &self.rx else { return };
        let fim = loop {
            match rx.try_recv() {
                Ok(Msg::Progresso(f)) => self.progresso = Some(f),
                Ok(Msg::Fim(resultado)) => break resultado,
                Err(TryRecvError::Empty) => return,
                // A thread terminou sem avisar (pânico): não deixe a tela esperando para sempre.
                Err(TryRecvError::Disconnected) => break Err("A operação foi interrompida.".to_owned()),
            }
        };
        match fim {
            Ok(itens) => self.itens = itens,
            Err(erro) => self.erro = Some(erro),
        }
        self.rx = None;
        self.progresso = None;
    }

    fn ui(&mut self, ui: &mut egui::Ui) {
        let fechou = self.erro.as_deref().is_some_and(|e| info_bar(ui, Severity::Error, "Não foi possível carregar", e, true));
        if fechou {
            self.erro = None;
        }
        let parado = self.rx.is_none();
        if enabled_if(ui, parado, |ui| button(ui, BtnKind::Standard, Some(icon::ARROWS_CLOCKWISE), "Recarregar")).clicked() {
            self.iniciar(ui.ctx());
        }
        if let Some(f) = self.progresso {
            progress_bar(ui, Some(f), ui.available_width());
        }
    }
}
```

## Valor que muda sozinho

Uso de CPU, relógio, contadores: colete em intervalo fixo, não a cada frame, e rearme o próximo
despertar a cada frame. Chame só na página que mostra o valor, assim o app volta a dormir quando
ela não está na tela.

```rust
#[derive(Default)]
struct Amostrador {
    ultima: Option<f64>, // `None` até a primeira leitura, feita já no primeiro frame
    valor: f32,
}

impl Amostrador {
    fn atualizar(&mut self, ctx: &egui::Context, intervalo: f64, ler: impl FnOnce() -> f32) {
        let agora = ctx.input(|i| i.time);
        if self.ultima.is_none_or(|t| agora - t >= intervalo) {
            self.ultima = Some(agora);
            self.valor = ler(); // leitura rápida (um arquivo de /proc); se demorar, use uma thread
        }
        // Sem isto a interface dorme e o valor congela até o usuário mexer o mouse.
        let falta = (self.ultima.unwrap_or(agora) + intervalo - agora).max(0.0);
        ctx.request_repaint_after(std::time::Duration::from_secs_f64(falta));
    }
}
```

## Página de configurações

Grupos com cabeçalho, um controle por card, efeito imediato (sem botão "Salvar"). Tema na ordem
das diretrizes do Windows: claro, escuro, sistema. O idioma fica logo depois do tema e troca a
interface no frame seguinte. Opções avançadas ficam num `settings_expander`,
que tem a mesma cara dos cards.

```rust
struct Config {
    modo: ThemeMode,
    idioma: Language,
    destaque: egui::Color32,
    iniciar_com_sistema: bool,
    intervalo_s: f64,
    volume: f32,
    relatorios: bool,
}

fn pagina_configuracoes(ui: &mut egui::Ui, c: &mut Config) {
    page(ui, "Configurações", |ui| {
        settings_group(ui, "Aparência", |ui| {
            settings_card(ui, Some(icon::PALETTE), "Tema do aplicativo", "Claro, escuro ou o mesmo do sistema.", |ui| {
                let modos = [ThemeMode::Light, ThemeMode::Dark, ThemeMode::System];
                let mut atual = modos.iter().position(|m| *m == c.modo).unwrap_or(2);
                if combo_box(ui, "tema", &mut atual, &["Claro", "Escuro", "Usar configuração do sistema"], 260.0) {
                    c.modo = modos[atual];
                    // Só quando a escolha muda: `set_theme` recria os estilos. Nunca a cada frame.
                    set_theme(ui.ctx(), c.modo, c.destaque);
                }
            });
            settings_card(ui, Some(icon::GLOBE), t("Idioma", "Language"), t("Português do Brasil ou inglês.", "Brazilian Portuguese or English."), |ui| {
                // Cada idioma aparece com o próprio nome; "Padrão do sistema" segue o desktop.
                let mut atual = Language::ALL.iter().position(|l| *l == c.idioma).unwrap_or(0);
                if combo_box(ui, "idioma", &mut atual, &Language::ALL.map(Language::label), 260.0) {
                    c.idioma = Language::ALL[atual];
                    set_language(c.idioma); // barato: só grava um atômico
                }
            });
        });
        settings_group(ui, "Comportamento", |ui| {
            settings_card(ui, Some(icon::POWER), "Iniciar com o sistema", "Abre ao entrar na sessão.", |ui| {
                toggle_switch(ui, &mut c.iniciar_com_sistema)
            });
            settings_card(ui, Some(icon::CLOCK), "Intervalo de atualização", "Em segundos.", |ui| {
                number_box(ui, "intervalo", &mut c.intervalo_s, 0.5..=60.0, 0.5, 140.0)
            });
            settings_card(ui, Some(icon::BELL), "Volume dos avisos", "", |ui| {
                const VALOR_W: f32 = 48.0;
                // O lado direito é montado da direita para a esquerda: o primeiro fica na ponta.
                ui.add_sized([VALOR_W, CONTROL_H], egui::Label::new(body(format!("{:.0}%", c.volume))));
                slider(ui, &mut c.volume, 0.0..=100.0, 160.0)
            });
            settings_expander(ui, "avancado", Some(icon::SLIDERS), "Opções avançadas", "Para diagnóstico.", false, |ui| {
                checkbox(ui, &mut c.relatorios, "Enviar relatórios de erro");
            });
        });
    });
}
```

## Guardar configurações

Com a feature `persistence` do eframe (acrescente em `Cargo.toml`), o que for gravado em `save`
volta em `cc.storage` na próxima execução. O eframe chama `save` sozinho, de tempos em tempos e
ao fechar. O idioma usa os códigos do próprio kit (`code` e `from_code`).

```rust
const CHAVE_TEMA: &str = "tema";
const CHAVE_IDIOMA: &str = "idioma";

/// Em `App::new`, antes de montar a interface: `set_language(carregar_idioma(cc));`
fn carregar_idioma(cc: &eframe::CreationContext<'_>) -> Language {
    cc.storage.and_then(|s| s.get_string(CHAVE_IDIOMA)).map_or(Language::System, |c| Language::from_code(&c))
}

/// Em `save`, junto com o tema: `storage.set_string(CHAVE_IDIOMA, language_choice().code().to_owned());`
fn salvar_idioma(storage: &mut dyn eframe::Storage) {
    storage.set_string(CHAVE_IDIOMA, language_choice().code().to_owned());
}

/// Em `App::new`, antes de `fluent::install`.
fn carregar_tema(cc: &eframe::CreationContext<'_>) -> ThemeMode {
    match cc.storage.and_then(|s| s.get_string(CHAVE_TEMA)).as_deref() {
        Some("claro") => ThemeMode::Light,
        Some("escuro") => ThemeMode::Dark,
        _ => ThemeMode::System,
    }
}

/// Em `impl eframe::App`: `fn save(&mut self, storage: &mut dyn eframe::Storage) { salvar_tema(storage, self.modo); }`
fn salvar_tema(storage: &mut dyn eframe::Storage, modo: ThemeMode) {
    let texto = match modo {
        ThemeMode::Light => "claro",
        ThemeMode::Dark => "escuro",
        ThemeMode::System => "sistema",
    };
    storage.set_string(CHAVE_TEMA, texto.to_owned());
}
```

## Grade de cards

Colunas que se reorganizam com a largura: três em janela larga, uma em janela estreita.

```rust
fn grade_de_cards(ui: &mut egui::Ui, cards: &[(&str, &str, String)]) {
    const CARD_MIN_W: f32 = 240.0;
    let n = responsive_columns(ui, CARD_MIN_W).min(cards.len().max(1));
    ui.columns(n, |colunas| {
        for (i, (icone, titulo, valor)) in cards.iter().enumerate() {
            card(&mut colunas[i % n], |ui| {
                ui.horizontal(|ui| {
                    ui.label(icon_text(icone, ICON));
                    ui.label(caption(*titulo));
                });
                ui.label(subtitle(valor.as_str()));
            });
        }
    });
}
```

## Gráficos

O kit não tem gráficos. Use `egui_plot` (ou desenhe com `ui.painter()`) dentro de um `card`, com
as cores do tema: série principal `accent().fill`; segunda série `pal().text_secondary`; faixa de
atenção `pal().caution` e de erro `pal().critical`; linhas de grade `pal().stroke_divider`; rótulos
de eixo com `caption(..)`. Nunca cores literais: elas quebram um dos dois temas.
