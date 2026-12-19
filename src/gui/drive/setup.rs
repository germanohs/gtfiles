//! Entrada manual pelo site e conexão dedicada para backups verificados.
use super::*;

const PROJECT: &str = "https://console.cloud.google.com/projectcreate";
const DRIVE_API: &str = "https://console.cloud.google.com/apis/library/drive.googleapis.com";
const BRANDING: &str = "https://console.cloud.google.com/auth/branding";
const AUDIENCE: &str = "https://console.cloud.google.com/auth/audience";
const CLIENTS: &str = "https://console.cloud.google.com/auth/clients";

impl DrivePanel {
    pub fn configuring(&self) -> bool {
        self.setup
    }

    pub fn drop_files(&mut self, files: Vec<PathBuf>) {
        if !self.setup {
            self.add_sources(files);
        } else if let [file] = files.as_slice()
            && file
                .extension()
                .is_some_and(|ext| ext.eq_ignore_ascii_case("json"))
        {
            self.connect_file(file.clone());
        } else {
            self.notice = Some((true, t!(
                "Solte apenas o arquivo JSON do Google. Para selecionar arquivos de backup, clique em Voltar.",
                "Drop only the Google JSON file. To select backup files, click Back."
            ).into()));
        }
    }

    pub(super) fn welcome_ui(&mut self, ui: &mut egui::Ui) {
        card(ui, |ui| {
            ui.label(subtitle(t!("Enviar pelo site", "Upload on the website")));
            ui.label(body(t!(
                "Abra o Drive e clique em Novo → Upload de pasta ou Upload de arquivo.",
                "Open Drive and click New → Folder upload or File upload."
            )));
            ui.label(caption(if self.sources.is_empty() {
                t!(
                    "Envio manual pelo navegador, sem configurar o rclone.",
                    "Upload manually in your browser without setting up rclone."
                )
            } else {
                t!(
                    "Escolha os itens no site. Abrir o Drive não envia sua seleção automaticamente.",
                    "Choose the items on the website. Opening Drive does not upload your selection automatically."
                )
            }));
            ui.add_space(SP_S);
            if button(
                ui,
                BtnKind::Accent,
                Some(icon::GLOBE),
                t!("Abrir o Drive", "Open Drive"),
            )
            .clicked()
            {
                open_in_browser(DRIVE_WEB);
            }
        });
        ui.add_space(SP_S);

        card(ui, |ui| {
            ui.label(subtitle(t!("Backup automático", "Automatic backup")));
            if self.missing_tool {
                ui.label(body(t!(
                    "Instale o rclone para agendar, verificar e restaurar backups. Depois clique em Atualizar conexões.",
                    "Install rclone to schedule, verify and restore backups. Then click Refresh connections."
                )));
                ui.horizontal_wrapped(|ui| {
                    help_link(
                        ui,
                        t!("Instalar o rclone", "Install rclone"),
                        "https://rclone.org/install/",
                    );
                    self.refresh_button(ui);
                });
                return;
            }
            ui.label(body(t!(
                "Configure uma conexão própria para agendar, verificar e restaurar backups sem depender da cota de login do rclone.",
                "Set up your own connection to schedule, verify and restore backups independently of rclone’s shared sign-in limit."
            )));
            if !self.sources.is_empty() {
                ui.label(caption(tf!(
                    "Itens selecionados: {}. Confira a lista antes de iniciar o backup.",
                    "Selected items: {}. Review the list before starting your backup.",
                    self.sources.len()
                )));
            }
            ui.add_space(SP_S);
            ui.horizontal_wrapped(|ui| {
                if button(
                    ui,
                    BtnKind::Standard,
                    Some(icon::USER),
                    t!("Configurar conexão própria", "Set up your own connection"),
                )
                .clicked()
                {
                    self.notice = None;
                    self.setup = true;
                }
                if button(
                    ui,
                    BtnKind::Subtle,
                    None,
                    t!("Tentar login compartilhado", "Try shared sign-in"),
                )
                .clicked()
                {
                    self.start(Job::Connect(Login::Simple));
                }
            });
            ui.label(caption(t!(
                "Se o login compartilhado mostrar o erro 403 de limite de acesso, use a conexão própria ou o site.",
                "If shared sign-in shows a 403 rate limit error, use your own connection or the website."
            )));
        });
        ui.add_space(SP_S);
        if !self.missing_tool {
            self.advanced_ui(ui);
        }
    }

    pub(super) fn setup_ui(&mut self, ui: &mut egui::Ui, dialogs: &NativeDialogs) {
        ui.horizontal_wrapped(|ui| {
            if button(
                ui,
                BtnKind::Subtle,
                Some(icon::ARROW_LEFT),
                t!("Voltar", "Back"),
            )
            .clicked()
            {
                self.setup = false;
                self.notice = None;
                self.secret.clear();
                self.client_id.clear();
            }
            help_link(ui, t!("Abrir o Drive", "Open Drive"), DRIVE_WEB);
        });
        ui.add_space(SP_S);
        card(ui, |ui| {
            ui.label(subtitle(t!("Conexão própria", "Your own connection")));
            ui.label(body(t!(
                "Arraste para cá o JSON baixado do Google Cloud ou use o botão abaixo. Autorize a conta no navegador.",
                "Drop the JSON file from Google Cloud here or use the button below. Authorize the account in your browser."
            )));
            ui.add_space(SP_S);
            if button(
                ui,
                BtnKind::Accent,
                Some(icon::FOLDER),
                t!("Escolher JSON e conectar…", "Choose JSON and connect…"),
            )
            .clicked()
            {
                let home = crate::platform::paths::home_dir();
                let downloads = home.join("Downloads");
                let start = if downloads.is_dir() {
                    &downloads
                } else {
                    &home
                };
                dialogs.pick_file(
                    ui.ctx(),
                    t!("Escolha o JSON do Google", "Choose the Google JSON file"),
                    start,
                    DialogPurpose::DriveCredentials,
                );
            }
            ui.label(caption(t!(
                "Guarde esse arquivo fora das pastas de backup. Ele contém as credenciais do aplicativo.",
                "Keep this file outside your backup folders. It contains app credentials."
            )));
        });
        ui.add_space(SP_S);
        card(ui, |ui| {
            ui.label(body_strong(t!(
                "Como obter o arquivo do Google",
                "How to get the file from Google"
            )));
            ui.label(caption(t!(
                "Abra cada etapa no navegador e selecione sempre o mesmo projeto.",
                "Open each step in your browser and use the same project throughout."
            )));
            for (step, detail, url) in [
                (
                    t!("1. Criar projeto", "1. Create project"),
                    t!(
                        "Use GTFiles como nome ou selecione um projeto seu.",
                        "Name it GTFiles or select your own existing project."
                    ),
                    PROJECT,
                ),
                (
                    t!("2. Ativar o Google Drive", "2. Enable Google Drive"),
                    t!(
                        "Na página Google Drive API, clique em Ativar.",
                        "On the Google Drive API page, click Enable."
                    ),
                    DRIVE_API,
                ),
                (
                    t!("3. Configurar o aplicativo", "3. Set up the app"),
                    t!(
                        "Clique em Começar, informe GTFiles e seu e-mail. Para uma conta pessoal, escolha Externo.",
                        "Click Get started and enter GTFiles and your email. For a personal account choose External."
                    ),
                    BRANDING,
                ),
                (
                    t!("4. Adicionar sua conta", "4. Add your account"),
                    t!(
                        "Se o projeto estiver em teste, adicione seu e-mail em Usuários de teste.",
                        "If the project is in testing, add your email under Test users."
                    ),
                    AUDIENCE,
                ),
                (
                    t!("5. Criar cliente OAuth", "5. Create OAuth client"),
                    t!(
                        "Escolha Aplicativo para computador, clique em Criar e baixe o JSON. Volte aqui e escolha o arquivo.",
                        "Choose Desktop app, click Create and download the JSON. Return here and choose the file."
                    ),
                    CLIENTS,
                ),
            ] {
                ui.add_space(SP_XS);
                help_link(ui, step, url);
                ui.label(caption(detail));
            }
            ui.add_space(SP_S);
            ui.label(caption(t!(
                "Em projetos externos em teste, a autorização vence em 7 dias. Para uso contínuo, confira o status de publicação em Público-alvo.",
                "Authorization expires in 7 days for external projects in testing. For ongoing use, check the publishing status under Audience."
            )));
        });
        ui.add_space(SP_S);
        self.advanced_ui(ui);
    }

    fn refresh_button(&mut self, ui: &mut egui::Ui) {
        if button(
            ui,
            BtnKind::Standard,
            Some(icon::ARROWS_CLOCKWISE),
            t!("Atualizar conexões", "Refresh connections"),
        )
        .clicked()
        {
            self.start(Job::Discover);
        }
    }

    pub(super) fn advanced_ui(&mut self, ui: &mut egui::Ui) {
        let expanded = expander(
            ui,
            "drive-advanced",
            t!("Opções avançadas", "Advanced options"),
            false,
            |ui| {
                self.refresh_button(ui);
                if self.remotes.iter().any(|r| r.kind == Kind::Managed) {
                    return;
                }
                ui.add_space(SP_S);
                ui.label(body_strong(t!(
                    "Informar credenciais manualmente",
                    "Enter credentials manually"
                )));
                ui.label(caption(t!(
                    "Use estes campos apenas se já tiver o ID e o segredo do cliente para computador.",
                    "Use these fields only if you already have a desktop client ID and secret."
                )));
                ui.label(body(t!(
                    "ID do cliente OAuth para computador",
                    "Desktop OAuth client ID"
                )));
                text_box(
                    ui,
                    &mut self.client_id,
                    "…apps.googleusercontent.com",
                    f32::INFINITY,
                );
                ui.label(body(t!("Segredo do cliente", "Client secret")));
                text_field(
                    ui,
                    egui::TextEdit::singleline(&mut self.secret)
                        .password(true)
                        .desired_width(f32::INFINITY),
                );
                let ready = !self.client_id.trim().is_empty() && !self.secret.trim().is_empty();
                if enabled_if(ui, ready, |ui| {
                    button(
                        ui,
                        BtnKind::Standard,
                        Some(icon::GLOBE),
                        t!(
                            "Conectar com estas credenciais",
                            "Connect with these credentials"
                        ),
                    )
                })
                .clicked()
                {
                    let client_id = self.client_id.trim().to_string();
                    let secret = self.secret.trim().to_string();
                    self.secret.clear();
                    self.start(Job::Connect(Login::Custom { client_id, secret }));
                }
            },
        );
        if expanded.is_none() {
            self.secret.clear();
        }
    }
}
