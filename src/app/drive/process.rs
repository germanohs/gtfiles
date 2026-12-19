//! Protocolo local do rclone. Nunca devolver logs brutos nem gravar os dados do OAuth.
use super::*;
use crate::platform::tools;
use std::io::{BufRead, BufReader, Read};
use std::process::{Command, Stdio};
use std::thread;
use std::time::{Duration, Instant};

// Quando o Google exibe uma tela de erro sem chamar o endereço de retorno,
// o processo de autorização local pode continuar esperando indefinidamente.
const LOGIN_TIMEOUT: Duration = Duration::from_secs(5 * 60);

#[derive(Clone)]
pub(super) struct Runner<'a> {
    pub executable: PathBuf,
    pub config: Option<PathBuf>,
    pub cancel: &'a CancelToken,
    pub report: &'a (dyn Fn(Progress) + Sync),
}

impl Runner<'_> {
    pub fn command(&self, action: &str) -> Command {
        let mut cmd = Command::new(&self.executable);
        tools::configure_background_command(&mut cmd);
        // Evitar opções implícitas que mudariam a seleção, os links ou o destino.
        for (key, _) in std::env::vars_os() {
            let name = key.to_string_lossy().to_ascii_uppercase();
            if name.starts_with("RCLONE_")
                && !matches!(name.as_str(), "RCLONE_CONFIG" | "RCLONE_CONFIG_PASS")
            {
                cmd.env_remove(key);
            }
        }
        if let Some(path) = &self.config {
            cmd.arg("--config").arg(path);
        }
        cmd.args(["--ask-password=false", "--use-json-log", action])
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        cmd
    }

    pub fn run(&self, cmd: &mut Command) -> io::Result<Vec<u8>> {
        self.execute(cmd, false).map(|(data, _)| data)
    }

    pub fn list(&self, cmd: &mut Command) -> io::Result<Vec<u8>> {
        self.execute(cmd, true).map(|(data, _)| data)
    }

    pub fn stats(&self, cmd: &mut Command) -> io::Result<Stats> {
        self.execute(cmd, false).map(|(_, stats)| stats)
    }

    fn execute(&self, cmd: &mut Command, allow_missing: bool) -> io::Result<(Vec<u8>, Stats)> {
        if self.cancel.is_cancelled() {
            return Err(cancelled());
        }
        let login = cmd.get_args().any(|arg| arg == "config_is_local=true");
        let mut child = cmd.spawn()?;
        let started = Instant::now();
        let stdout = child.stdout.take().unwrap();
        let stderr = child.stderr.take().unwrap();
        // Drenar os dois pipes, inclusive enquanto a autorização aguarda o navegador.
        thread::scope(|scope| {
            let output = scope.spawn(move || {
                let mut data = Vec::new();
                let mut stream = stdout.take(16 * 1024 * 1024 + 1);
                stream.read_to_end(&mut data)?;
                if stream.limit() == 0 {
                    io::copy(&mut stream.into_inner(), &mut io::sink())?;
                    return Err(io::Error::other(t!(
                        "Listagem muito grande.",
                        "Listing too large."
                    )));
                }
                Ok(data)
            });
            let report = self.report;
            let log = scope.spawn(move || {
                let mut reason = None;
                let mut last = Stats::default();
                for line in BufReader::new(stderr).lines().map_while(Result::ok) {
                    if let Ok(event) = serde_json::from_str::<Log>(&line) {
                        if login && let Some(url) = login_url(&event.msg) {
                            report(Progress::LoginUrl(url.to_owned()));
                        }
                        if let Some(stats) = event.stats {
                            last = stats;
                            report(Progress::Stats(last.clone()));
                        }
                        if reason.is_none() || login && event.msg.contains("rate_limit_exceeded") {
                            reason = error_hint(&event.msg, login);
                        }
                    }
                }
                (reason, last)
            });
            let status = loop {
                if self.cancel.is_cancelled() {
                    let _ = child.kill();
                    let _ = child.wait();
                    return Err(cancelled());
                }
                match child.try_wait() {
                    Ok(Some(status)) => break status,
                    Ok(None) if login && started.elapsed() >= LOGIN_TIMEOUT => {
                        let _ = child.kill();
                        let _ = child.wait();
                        return Err(io::Error::new(
                            io::ErrorKind::TimedOut,
                            t!(
                                "O Google não concluiu o login em 5 minutos. Abra o Drive pelo site ou tente conectar novamente.",
                                "Google did not complete sign-in within 5 minutes. Open Drive on the web or try connecting again."
                            ),
                        ));
                    }
                    Ok(None) => thread::sleep(Duration::from_millis(80)),
                    Err(err) => {
                        let _ = child.kill();
                        let _ = child.wait();
                        return Err(err);
                    }
                }
            };
            let data = output.join().unwrap()?;
            let (reason, stats) = log.join().unwrap();
            if status.success() {
                return Ok((data, stats));
            }
            if allow_missing && status.code() == Some(3) {
                return Ok((b"[]".to_vec(), stats));
            }
            if login {
                return Err(io::Error::other(reason.unwrap_or(t!(
                    "O login não foi concluído. Tente conectar de novo ou use o site do Drive.",
                    "Sign-in did not finish. Try again or use the Drive website."
                ))));
            }
            let hint = reason.unwrap_or_else(|| match status.code() {
                Some(3 | 4) => t!(
                    "Arquivo ou pasta não encontrado.",
                    "File or folder not found."
                ),
                Some(5) => t!(
                    "Erro temporário. Confira a rede e tente novamente.",
                    "Temporary error. Check the network and retry."
                ),
                Some(1) => t!(
                    "Atualize o rclone e tente novamente.",
                    "Update rclone and try again."
                ),
                _ => t!(
                    "Confira a conexão, as permissões e o espaço disponível.",
                    "Check the connection, permissions and available space."
                ),
            });
            Err(io::Error::other(hint))
        })
    }
}

// Traduza só as causas conhecidas. O texto original pode conter detalhes da conta.
fn error_hint(message: &str, login: bool) -> Option<&'static str> {
    let msg = message.to_lowercase();
    let limited = msg.contains("ratelimitexceeded")
        || msg.contains("rate_limit_exceeded")
        || msg.contains("too many requests")
        || msg.contains("sign-in rate limit");
    Some(if login && limited {
        t!(
            "Erro 403. O Google limitou novos logins deste aplicativo. Use o site do Drive ou configure uma conexão própria.",
            "Error 403. Google has limited new sign-ins for this app. Use the Drive website or set up your own connection."
        )
    } else if limited {
        t!(
            "O Google limitou os pedidos por enquanto. Tente de novo mais tarde.",
            "Google is limiting requests. Please try again later."
        )
    } else if msg.contains("quotaexceeded") || msg.contains("insufficient storage") {
        t!(
            "Confira o espaço livre no Google Drive.",
            "Check the free space in Google Drive."
        )
    } else if msg.contains("address already in use")
        || msg.contains("only one usage of each socket")
    {
        t!(
            "Já há um login aberto. Feche a outra tentativa e tente novamente.",
            "Another sign-in is in progress. Close it and try again."
        )
    } else if msg.contains("access_denied") || msg.contains("access denied by user") {
        t!(
            "O Google não autorizou o acesso. Tente novamente ou envie pelo site.",
            "Google did not grant access. Try again or upload on the website."
        )
    } else if msg.contains("invalid_grant")
        || msg.contains("invalid_client")
        || (msg.contains("oauth") && msg.contains("failed"))
    {
        t!(
            "Não foi possível confirmar o acesso. Entre novamente na conta do Google.",
            "Could not confirm access. Sign in to your Google Account again."
        )
    } else if msg.contains("password") && msg.contains("config") {
        t!(
            "Desbloqueie a configuração do rclone.",
            "Unlock your rclone configuration."
        )
    } else {
        return None;
    })
}

// Apenas o endereço temporário do servidor local do rclone. Nunca abrir endereços
// arbitrários encontrados nos logs ou expor o valor de state em mensagens de erro.
fn login_url(message: &str) -> Option<&str> {
    const PREFIX: &str = "http://127.0.0.1:53682/auth?state=";
    message.split_whitespace().find(|word| {
        word.strip_prefix(PREFIX).is_some_and(|state| {
            (16..=128).contains(&state.len())
                && state
                    .bytes()
                    .all(|c| c.is_ascii_alphanumeric() || c == b'_' || c == b'-')
        })
    })
}

#[derive(Deserialize)]
struct Log {
    #[serde(default)]
    msg: String,
    stats: Option<Stats>,
}

fn cancelled() -> io::Error {
    io::Error::new(
        io::ErrorKind::Interrupted,
        t!("Operação cancelada.", "Operation canceled."),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reopen_only_accepts_the_rclone_callback() {
        let url = "http://127.0.0.1:53682/auth?state=abcd-1234_abcd5678";
        assert_eq!(login_url(&format!("Go to {url}\n")), Some(url));
        for invalid in [
            url.replace("127.0.0.1", "example.com"),
            url.replace("53682", "8080"),
            url.replace("state=", "code="),
            format!("{url}&continue=example.com"),
            format!("{url}/path"),
            format!("{url}#fragment"),
            "http://127.0.0.1:53682/auth?state=".into(),
        ] {
            assert!(login_url(&invalid).is_none());
        }
    }

    #[test]
    fn hints_do_not_forward_oauth_details() {
        for message in [
            "access_denied",
            "invalid_grant",
            "userRateLimitExceeded",
            "storageQuotaExceeded",
            "bind: address already in use",
        ] {
            let hint = error_hint(&format!("{message} private-data"), false).unwrap();
            assert!(!hint.contains("private-data"));
        }
        assert_eq!(error_hint("private-data", false), None);
    }

    #[test]
    fn distinguishes_login_limits_from_transfer_limits() {
        for code in [
            "rate_limit_exceeded",
            "rateLimitExceeded",
            "sign-in rate limit",
        ] {
            let message = format!("oauth failed: {code} (private)");
            let login = error_hint(&message, true).unwrap();
            assert!(login.contains("403"));
            assert!(!login.contains("private"));
            assert_ne!(login, error_hint(&message, false).unwrap());
        }
    }
}
