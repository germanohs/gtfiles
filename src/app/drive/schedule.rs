//! Plano local por usuário. Nunca executar instruções de upload de um GTFiles.conf portátil.
use jiff::{Span, Timestamp, ZonedDateTime, tz::TimeZone};
use serde::{Deserialize, Serialize};
use std::fs;
use std::io;
use std::path::PathBuf;

use super::{Remote, invalid, lock, private_dir};

/// Espera até tentar de novo um backup agendado que falhou.
const RETRY_SECONDS: i64 = 3600;

#[derive(Serialize, Deserialize, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Frequency {
    #[default]
    Daily,
    Weekly,
    Monthly,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct Schedule {
    pub remote: Remote,
    pub sources: Vec<PathBuf>,
    pub frequency: Frequency,
    next: i64,
}

impl Schedule {
    pub fn load() -> io::Result<Option<Self>> {
        match fs::read(private_dir().join("schedule.json")) {
            Ok(bytes) => Ok(Some(serde_json::from_slice(&bytes)?)),
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
            Err(e) => Err(e),
        }
    }

    pub fn due(&self) -> bool {
        Timestamp::now().as_second() >= self.next
    }

    pub fn next_run(&self) -> String {
        Timestamp::from_second(self.next)
            .map(|t| {
                t.to_zoned_datetime(TimeZone::system())
                    .strftime("%d/%m/%Y %H:%M")
                    .to_string()
            })
            .unwrap_or_default()
    }

    pub fn create(remote: Remote, sources: Vec<PathBuf>, frequency: Frequency) -> io::Result<Self> {
        if sources.is_empty()
            || sources
                .iter()
                .any(|p| !p.is_absolute() || p.to_str().is_none())
        {
            return Err(invalid());
        }
        let _guard = lock()?;
        let mut plan = Self {
            remote,
            sources,
            frequency,
            next: 0,
        };
        plan.advance(ZonedDateTime::now())?;
        plan.save(false)?;
        Ok(plan)
    }

    pub fn remove(&self) -> io::Result<()> {
        let _guard = lock()?;
        self.ensure_current()?;
        fs::remove_file(private_dir().join("schedule.json"))
    }

    fn advance(&mut self, now: ZonedDateTime) -> io::Result<()> {
        let interval = match self.frequency {
            Frequency::Daily => Span::new().days(1),
            Frequency::Weekly => Span::new().weeks(1),
            Frequency::Monthly => Span::new().months(1),
        };
        self.next = now
            .checked_add(interval)
            .map_err(io::Error::other)?
            .timestamp()
            .as_second();
        Ok(())
    }

    fn save(&self, replace: bool) -> io::Result<()> {
        let mut file = tempfile::NamedTempFile::new_in(private_dir())?;
        serde_json::to_writer(&mut file, self)?;
        file.as_file().sync_all()?;
        let path = private_dir().join("schedule.json");
        if replace {
            file.persist(path)?;
        } else {
            file.persist_noclobber(path)?;
        }
        Ok(())
    }

    fn ensure_current(&self) -> io::Result<()> {
        if Self::load()?.as_ref() != Some(self) {
            return Err(io::Error::other(t!(
                "Agendamento alterado em outra janela.",
                "Schedule changed in another window."
            )));
        }
        Ok(())
    }

    // Sob o bloqueio do backup. Evita duplicação em duas janelas e repetição em loop após falha.
    // Uma falha (rede ainda fora depois do sono, app fechado no meio) tenta de novo em uma hora,
    // não no próximo dia, semana ou mês. Devolve o plano gravado agora e o que `finish` grava.
    pub(super) fn claim(&self) -> io::Result<(Self, Self)> {
        self.ensure_current()?;
        if !self.due() {
            return Err(invalid());
        }
        // A próxima data conta do início: do fim, a duração do backup se somaria a cada vez.
        let mut done = self.clone();
        done.advance(ZonedDateTime::now())?;
        let mut retry = self.clone();
        retry.next = Timestamp::now().as_second() + RETRY_SECONDS;
        retry.save(true)?;
        Ok((retry, done))
    }

    /// Depois de um backup concluído. Um plano alterado noutra janela no meio fica como está.
    pub(super) fn finish(&self, done: &Self) -> io::Result<()> {
        self.ensure_current()?;
        done.save(true)
    }
}

#[cfg(test)]
mod tests {
    use super::super::Kind;
    use super::*;

    #[test]
    fn schedule_respects_calendar_boundaries() {
        let now: ZonedDateTime = "2026-01-31T10:00:00+00:00[UTC]".parse().unwrap();
        for (frequency, day) in [
            (Frequency::Daily, 1),
            (Frequency::Weekly, 7),
            (Frequency::Monthly, 28),
        ] {
            let mut s = Schedule {
                remote: Remote {
                    name: "demo".into(),
                    kind: Kind::Drive,
                },
                sources: vec![],
                frequency,
                next: 0,
            };
            s.advance(now.clone()).unwrap();
            assert_eq!(s.next, now.timestamp().as_second() + day * 86400);
        }
    }
}
