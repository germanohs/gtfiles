//! Diálogo "Conectar a servidor": conexão, descoberta de servidores e lista de compartilhamentos.
#[cfg(test)]
mod tests;
mod view;

use kit_rune::prelude::*;

use super::app::GtApp;
use super::background::Request;
use crate::core::network_models::{
    DiscoveredHost, NetworkBookmark, NetworkConnectRequest, NetworkProtocol, NetworkShare,
    parse_network_uri, validate_credential_value,
};

// Chaves dos campos na tela. O erro guarda a do campo a que pertence.
const HOST: &str = "net-host";
const PORT: &str = "net-port";
const SHARE: &str = "net-share";
const USER: &str = "net-user";
const PASSWORD: &str = "net-password";
const DOMAIN: &str = "net-domain";
const NAME: &str = "net-name";

pub struct NetworkForm {
    name: TextEdit,
    protocol: NetworkProtocol,
    protocol_open: bool,
    host: TextEdit,
    port: TextEdit,
    share: TextEdit,
    user: TextEdit,
    password: TextEdit,
    domain: TextEdit,
    kernel_cifs: bool,
    save: bool,
    error: Option<(&'static str, String)>,
    discovery: Request<Vec<DiscoveredHost>>,
    shares: Request<Vec<NetworkShare>>,
    /// O diálogo acabou de abrir: o teclado ainda precisa ir para o primeiro campo.
    opening: bool,
}

impl Default for NetworkForm {
    fn default() -> Self {
        Self {
            name: TextEdit::default(),
            protocol: NetworkProtocol::Smb,
            protocol_open: false,
            host: TextEdit::default(),
            port: TextEdit::default(),
            share: TextEdit::default(),
            user: TextEdit::default(),
            password: TextEdit::default().secure(),
            domain: TextEdit::default(),
            kernel_cifs: false,
            save: true,
            error: None,
            discovery: Request::Idle,
            shares: Request::Idle,
            opening: true,
        }
    }
}

/// O texto sem espaços nas pontas, ou `None` se não sobrar nada.
fn filled(field: &TextEdit) -> Option<String> {
    let text = field.text.trim();
    (!text.is_empty()).then(|| text.to_string())
}

impl NetworkForm {
    pub fn from_request(r: &NetworkConnectRequest) -> Self {
        let edit = |value: &Option<String>| TextEdit::new(value.as_deref().unwrap_or_default());
        Self {
            protocol: r.protocol,
            host: TextEdit::new(r.host.as_str()),
            port: edit(&r.port.map(|p| p.to_string())),
            share: TextEdit::new(r.share_or_path.as_str()),
            user: edit(&r.username),
            password: edit(&r.password).secure(),
            domain: edit(&r.domain),
            kernel_cifs: r.prefer_kernel_cifs,
            save: false,
            ..Default::default()
        }
    }

    pub fn from_bookmark(b: &NetworkBookmark) -> Self {
        Self {
            name: TextEdit::new(b.name.as_str()),
            save: true,
            ..Self::from_request(&b.to_connect_request())
        }
    }

    /// O pedido de conexão, ou a chave do campo errado e como corrigi-lo.
    fn request(&self) -> Result<NetworkConnectRequest, (&'static str, String)> {
        // O campo também aceita um endereço inteiro. Separar as partes aqui evita que uma senha
        // escrita nele vá parar no atalho gravado em disco.
        let host = self.host.text.trim();
        let typed = parse_network_uri(host);
        if host.is_empty() || (typed.is_none() && host.contains("://")) {
            let hint = t!(
                "Informe o servidor (nome ou IP).",
                "Enter the server (name or IP)."
            );
            return Err((HOST, hint.into()));
        }
        let typed = typed.unwrap_or_else(|| NetworkConnectRequest {
            protocol: self.protocol,
            host: host.to_string(),
            port: None,
            share_or_path: String::new(),
            username: None,
            password: None,
            domain: None,
            prefer_kernel_cifs: false,
        });
        let port = match self.port.text.trim() {
            "" => typed.port,
            port => Some(port.parse().ok().filter(|&p| p > 0).ok_or_else(|| {
                let hint = t!("Use de 1 a 65535.", "Use 1 to 65535.");
                (PORT, hint.to_string())
            })?),
        };
        for (key, label, field) in [
            (USER, t!("Usuário", "Username"), &self.user),
            (DOMAIN, t!("Domínio", "Domain"), &self.domain),
        ] {
            validate_credential_value(label, &field.text).map_err(|e| (key, e))?;
        }
        let password = &self.password.text;
        Ok(NetworkConnectRequest {
            port,
            share_or_path: filled(&self.share).unwrap_or(typed.share_or_path),
            username: filled(&self.user).or(typed.username),
            password: (!password.is_empty())
                .then(|| password.to_string())
                .or(typed.password),
            domain: filled(&self.domain).or(typed.domain),
            prefer_kernel_cifs: self.kernel_cifs,
            ..typed
        })
    }

    fn bookmark(&self, request: &NetworkConnectRequest) -> NetworkBookmark {
        let name = filled(&self.name).unwrap_or_else(|| {
            let share = request.share_or_path.trim_matches('/');
            if share.is_empty() {
                request.host.clone()
            } else {
                tf!("{share} em {}", "{share} on {}", request.host)
            }
        });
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

    /// Computador escolhido na lista: preenche o servidor e o protocolo.
    fn pick_host(&mut self, host: &str, protocol: Option<NetworkProtocol>) {
        self.host.replace_text(host);
        if let Some(protocol) = protocol {
            self.protocol = protocol;
        }
        self.host_changed();
    }

    /// Os compartilhamentos listados eram de outro servidor.
    fn host_changed(&mut self) {
        self.error = None;
        self.shares = Request::Idle;
    }
}

impl GtApp {
    pub(super) fn poll_network(&mut self, _tx: &mut Tx) -> bool {
        let Some(form) = &mut self.network else {
            return false;
        };
        if std::mem::take(&mut form.opening) {
            self.focus = Some(HOST);
        }
        form.discovery.poll() | form.shares.poll()
    }

    /// Fecha o diálogo. Leva junto a senha digitada e as consultas em andamento.
    fn close_network(&mut self) {
        self.network = None;
        self.focus = Some("list");
    }

    fn connect_server(&mut self) {
        let Some(form) = &mut self.network else {
            return;
        };
        match form.request() {
            Ok(request) => {
                if form.save {
                    self.ctrl.save_network_bookmark(form.bookmark(&request));
                }
                self.ctrl.connect_network(request);
                self.close_network();
            }
            Err(error) => {
                self.focus = Some(error.0);
                form.error = Some(error);
            }
        }
    }

    fn discover_servers(&mut self) {
        if let Some(form) = &mut self.network {
            form.discovery = Request::start(&self.waker, || {
                Ok(crate::platform::network::discover_network_hosts())
            });
            // O botão fica desativado durante a busca e perderia o teclado.
            self.focus = Some(HOST);
        }
    }

    fn list_shares(&mut self) {
        let Some(form) = &mut self.network else {
            return;
        };
        let host = form.host.text.to_string();
        let (user, domain) = (filled(&form.user), filled(&form.domain));
        let password = &form.password.text;
        let password = (!password.is_empty()).then(|| password.to_string());
        form.shares = Request::start(&self.waker, move || {
            crate::platform::network::list_smb_shares(
                &host,
                user.as_deref(),
                password.as_deref(),
                domain.as_deref(),
            )
        });
        self.focus = Some(SHARE);
    }
}
