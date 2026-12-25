//! Diálogo de conexão, descoberta de servidores e listagem de compartilhamentos.
use eframe::egui::{self, RichText};

use super::app::GtApp;
use super::background::Request;
use super::controls::choice;
use crate::core::network_models::{
    DiscoveredHost, NetworkBookmark, NetworkConnectRequest, NetworkProtocol, NetworkShare,
};
use crate::fluent::{icon as I, *};

const FIELD_W: f32 = 340.0;
const PORT_W: f32 = 96.0;

pub struct NetworkForm {
    pub name: String,
    pub protocol: NetworkProtocol,
    pub host: String,
    pub port: String,
    pub share: String,
    pub user: String,
    pub password: String,
    pub domain: String,
    pub kernel_cifs: bool,
    pub save: bool,
    pub error: Option<String>,
    discovery: Request<Vec<DiscoveredHost>>,
    shares: Request<Vec<NetworkShare>>,
}

impl Default for NetworkForm {
    fn default() -> Self {
        Self {
            name: String::new(),
            protocol: NetworkProtocol::Smb,
            host: String::new(),
            port: String::new(),
            share: String::new(),
            user: String::new(),
            password: String::new(),
            domain: String::new(),
            kernel_cifs: false,
            save: true,
            error: None,
            discovery: Request::Idle,
            shares: Request::Idle,
        }
    }
}

impl NetworkForm {
    pub fn from_request(r: &NetworkConnectRequest) -> Self {
        Self {
            protocol: r.protocol,
            host: r.host.clone(),
            port: r.port.map(|p| p.to_string()).unwrap_or_default(),
            share: r.share_or_path.clone(),
            user: r.username.clone().unwrap_or_default(),
            password: if cfg!(target_os = "macos") {
                String::new()
            } else {
                r.password.clone().unwrap_or_default()
            },
            domain: r.domain.clone().unwrap_or_default(),
            kernel_cifs: r.prefer_kernel_cifs,
            save: false,
            ..Default::default()
        }
    }

    pub fn from_bookmark(b: &NetworkBookmark) -> Self {
        Self {
            name: b.name.clone(),
            save: true,
            ..Self::from_request(&b.to_connect_request())
        }
    }

    fn opt(s: &str) -> Option<String> {
        let t = s.trim();
        (!t.is_empty()).then(|| t.to_string())
    }

    fn request(&self) -> Result<NetworkConnectRequest, String> {
        if self.host.trim().is_empty() {
            return Err(t!(
                "Informe o servidor (nome ou IP).",
                "Enter the server (name or IP)."
            )
            .into());
        }
        let port = if self.port.trim().is_empty() {
            None
        } else {
            Some(
                self.port
                    .trim()
                    .parse::<u16>()
                    .map_err(|_| t!("Porta inválida.", "Invalid port.").to_string())?,
            )
        };
        for (label, v) in [
            (t!("Usuário", "Username"), &self.user),
            (t!("Domínio", "Domain"), &self.domain),
        ] {
            crate::core::network_models::validate_credential_value(label, v)?;
        }
        let req = NetworkConnectRequest {
            protocol: self.protocol,
            host: self.host.trim().to_string(),
            port,
            share_or_path: self.share.trim().to_string(),
            username: Self::opt(&self.user),
            password: (!self.password.is_empty()).then(|| self.password.clone()),
            domain: Self::opt(&self.domain),
            prefer_kernel_cifs: self.kernel_cifs,
        };
        #[cfg(target_os = "macos")]
        crate::platform::network::validate_request(&req)?;
        Ok(req)
    }

    fn bookmark(&self, request: &NetworkConnectRequest) -> NetworkBookmark {
        let name = if self.name.trim().is_empty() {
            if self.share.trim().is_empty() {
                self.host.trim().to_string()
            } else {
                tf!(
                    "{} em {}",
                    "{} on {}",
                    self.share.trim().trim_matches('/'),
                    self.host.trim()
                )
            }
        } else {
            self.name.trim().to_string()
        };
        NetworkBookmark {
            name,
            protocol: request.protocol,
            host: request.host.clone(),
            port: request.port,
            share_or_path: request.share_or_path.clone(),
            username: request.username.clone(),
            domain: request.domain.clone(),
            prefer_kernel_cifs: request.prefer_kernel_cifs,
        }
    }

    fn ui(&mut self, ui: &mut egui::Ui) {
        self.server_fields(ui);
        self.credential_fields(ui);
        checkbox(
            ui,
            &mut self.save,
            t!(
                "Salvar atalho na barra lateral",
                "Save shortcut in the sidebar"
            ),
        );
        if self.save {
            text_box(
                ui,
                &mut self.name,
                t!("Nome do atalho", "Shortcut name"),
                FIELD_W,
            );
        }
        if let Some(e) = &self.error {
            ui.label(RichText::new(e).color(pal().critical));
        }
        if cfg!(target_os = "macos") {
            ui.label(caption(t!(
                "O macOS pedirá a senha se necessário. Para outros protocolos, use o Finder.",
                "macOS will ask for a password if needed. Use Finder for other protocols."
            )));
            return;
        }
        divider(ui);
        self.discovery.poll();
        self.shares.poll();
        self.discovery_buttons(ui);
        self.host_list(ui);
        self.share_list(ui);
        ui.label(caption(t!(
            "Usa KIO-FUSE, GVFS, CIFS/NFS do kernel ou sshfs — o melhor disponível.",
            "Uses KIO-FUSE, GVFS, kernel CIFS/NFS or sshfs — the best available."
        )));
    }

    fn server_fields(&mut self, ui: &mut egui::Ui) {
        ui.horizontal_wrapped(|ui| {
            ui.vertical(|ui| {
                ui.label(body(t!("Protocolo", "Protocol")));
                if cfg!(target_os = "macos") {
                    ui.label(body(self.protocol.label()));
                } else {
                    let options: Vec<_> = NetworkProtocol::ALL
                        .iter()
                        .map(|&p| (p, p.label()))
                        .collect();
                    choice(ui, "proto", &mut self.protocol, &options, 240.0);
                }
            });
            ui.vertical(|ui| {
                ui.label(body(t!("Porta", "Port")));
                text_box(ui, &mut self.port, t!("padrão", "default"), PORT_W);
            });
        });
        ui.label(body(t!("Servidor", "Server")));
        let host_hint = if cfg!(target_os = "macos") {
            t!("Nome ou IP do servidor", "Server name or IP address")
        } else {
            t!(
                "Nome, IP ou smb://servidor/pasta",
                "Name, IP or smb://server/folder"
            )
        };
        text_box(ui, &mut self.host, host_hint, FIELD_W);
        ui.label(body(if self.protocol == NetworkProtocol::Smb {
            t!("Compartilhamento", "Share")
        } else {
            t!("Caminho", "Path")
        }));
        text_box(
            ui,
            &mut self.share,
            if self.protocol == NetworkProtocol::Smb {
                t!("ex.: Publico", "e.g. Public")
            } else {
                t!("ex.: /home/usuario", "e.g. /home/user")
            },
            FIELD_W,
        );
    }

    fn credential_fields(&mut self, ui: &mut egui::Ui) {
        ui.horizontal_wrapped(|ui| {
            ui.vertical(|ui| {
                ui.label(body(t!("Usuário", "Username")));
                text_box(ui, &mut self.user, t!("Opcional", "Optional"), 200.0);
            });
            #[cfg(not(target_os = "macos"))]
            ui.vertical(|ui| {
                ui.label(body(t!("Senha", "Password")));
                text_field(
                    ui,
                    egui::TextEdit::singleline(&mut self.password)
                        .password(true)
                        .hint_text(t!("Não é salva em disco", "Not saved to disk"))
                        .desired_width(200.0),
                );
            });
        });
        if self.protocol == NetworkProtocol::Smb {
            ui.label(body(t!("Domínio", "Domain")));
            text_box(
                ui,
                &mut self.domain,
                t!("Opcional (ex.: WORKGROUP)", "Optional (e.g. WORKGROUP)"),
                FIELD_W,
            );
            #[cfg(target_os = "linux")]
            checkbox(
                ui,
                &mut self.kernel_cifs,
                t!(
                    "Preferir a montagem CIFS do kernel (mais rápida)",
                    "Prefer the kernel CIFS mount (faster)"
                ),
            );
        }
    }

    fn discovery_buttons(&mut self, ui: &mut egui::Ui) {
        ui.horizontal_wrapped(|ui| {
            if enabled_if(ui, !self.discovery.pending(), |ui| {
                button(
                    ui,
                    BtnKind::Standard,
                    Some(I::GLOBE),
                    t!("Descobrir na rede local", "Discover on the local network"),
                )
            })
            .clicked()
            {
                self.discovery = Request::start(ui.ctx(), || {
                    Ok(crate::platform::network::discover_network_hosts())
                });
            }
            if self.protocol == NetworkProtocol::Smb
                && enabled_if(
                    ui,
                    !self.shares.pending() && !self.host.trim().is_empty(),
                    |ui| {
                        button(
                            ui,
                            BtnKind::Standard,
                            Some(I::FOLDER_OPEN),
                            t!("Listar compartilhamentos", "List shares"),
                        )
                    },
                )
                .clicked()
            {
                let host = self.host.clone();
                let user = Self::opt(&self.user);
                let password = (!self.password.is_empty()).then(|| self.password.clone());
                let domain = Self::opt(&self.domain);
                self.shares = Request::start(ui.ctx(), move || {
                    crate::platform::network::list_smb_shares(
                        &host,
                        user.as_deref(),
                        password.as_deref(),
                        domain.as_deref(),
                    )
                });
            }
            if self.discovery.pending() || self.shares.pending() {
                progress_ring(ui, None, 20.0);
            }
        });
    }

    /// Computadores encontrados: o clique preenche o servidor e o protocolo.
    fn host_list(&mut self, ui: &mut egui::Ui) {
        let mut picked_host = None;
        if let Request::Done(Err(error)) = &self.discovery {
            ui.label(RichText::new(error).color(pal().critical));
        }
        if let Request::Done(Ok(hosts)) = &self.discovery {
            if hosts.is_empty() {
                ui.label(caption(t!(
                    "Nenhum computador encontrado (avahi-browse / nmblookup).",
                    "No computers found (avahi-browse / nmblookup)."
                )));
            }
            egui::ScrollArea::vertical()
                .id_salt("hosts")
                .max_height(120.0)
                .show(ui, |ui| {
                    for h in hosts {
                        let protos = h
                            .protocols
                            .iter()
                            .map(|p| p.short_badge())
                            .collect::<Vec<_>>()
                            .join(" · ");
                        if list_item(
                            ui,
                            false,
                            Some(I::COMPUTER_TOWER),
                            &format!("{}   {}   {}", h.display_name, h.address, protos),
                        )
                        .clicked()
                        {
                            let host = if h.hostname.is_empty() {
                                h.address.clone()
                            } else {
                                h.hostname.clone()
                            };
                            picked_host = Some((host, h.protocols.first().copied()));
                        }
                    }
                });
        }
        if let Some((host, proto)) = picked_host {
            self.host = host;
            if let Some(pr) = proto {
                self.protocol = pr;
            }
        }
    }

    fn share_list(&mut self, ui: &mut egui::Ui) {
        let mut picked_share: Option<String> = None;
        if let Request::Done(res) = &self.shares {
            match res {
                Ok(list) => {
                    egui::ScrollArea::vertical()
                        .id_salt("shares")
                        .max_height(120.0)
                        .show(ui, |ui| {
                            for s in list {
                                if list_item(
                                    ui,
                                    false,
                                    Some(I::SHARE_NETWORK),
                                    &format!("{}   {}", s.name, s.comment),
                                )
                                .clicked()
                                {
                                    picked_share = Some(s.name.clone());
                                }
                            }
                        });
                }
                Err(e) => {
                    ui.label(RichText::new(e).color(pal().critical));
                }
            }
        }
        if let Some(share) = picked_share {
            self.share = share;
        }
    }
}

impl GtApp {
    /// "Conectar a servidor" como ContentDialog do WinUI 3.
    pub(super) fn network_window(&mut self, ctx: &egui::Context) {
        let Some(f) = self.network.as_mut() else {
            return;
        };
        let r = content_dialog(
            ctx,
            t!("Conectar a servidor", "Connect to server"),
            Some(t!("Conectar", "Connect")),
            None,
            t!("Cancelar", "Cancel"),
            DialogResult::Primary,
            |ui| f.ui(ui),
        );
        match r {
            Some(DialogResult::Primary) => match f.request() {
                Ok(req) => {
                    if f.save {
                        self.ctrl.save_network_bookmark(f.bookmark(&req));
                    }
                    self.ctrl.connect_network(req);
                    self.network = None;
                }
                Err(e) => f.error = Some(e),
            },
            Some(_) => self.network = None,
            None => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn atalho_reutiliza_conexao_validada_sem_guardar_senha() {
        let form = NetworkForm {
            host: " servidor ".into(),
            port: " 445 ".into(),
            user: " pessoa ".into(),
            #[cfg(not(target_os = "macos"))]
            password: "exemplo".into(),
            share: "Pasta".into(),
            ..Default::default()
        };
        let request = form.request().unwrap();
        let bookmark = form.bookmark(&request);
        let restored = NetworkForm::from_bookmark(&bookmark);
        assert_eq!(restored.host, "servidor");
        assert_eq!(restored.port, "445");
        assert_eq!(restored.user, "pessoa");
        assert_eq!(restored.share, "Pasta");
        assert!(restored.password.is_empty());
    }
}
