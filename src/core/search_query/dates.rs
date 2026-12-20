use super::SearchQueryError;
use jiff::{Timestamp, civil::Date, tz::TimeZone};
use std::{cell::LazyCell, time::SystemTime};

/// Optional inclusive local calendar day bounds (`De` ..= `Até`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct DateRange {
    pub after: Option<Date>,
    pub before: Option<Date>,
}

impl DateRange {
    pub fn new(after: Option<Date>, before: Option<Date>) -> Self {
        Self { after, before }
    }

    pub fn has_criteria(&self) -> bool {
        self.after.is_some() || self.before.is_some()
    }

    pub fn validate(&self, label: &str) -> Result<Self, SearchQueryError> {
        if let (Some(a), Some(b)) = (self.after, self.before)
            && a > b
        {
            return Err(SearchQueryError(tf!(
                "O período de {label} é inválido: Depois de deve ser anterior ou igual a Antes de.",
                "The {label} date range is invalid: the start date must be earlier than or equal to the end date."
            )));
        }
        Ok(*self)
    }

    pub fn matches_date(&self, day: Date) -> bool {
        if let Some(a) = self.after
            && day < a
        {
            return false;
        }
        if let Some(b) = self.before
            && day > b
        {
            return false;
        }
        true
    }

    pub fn matches_system_time(&self, st: Option<SystemTime>) -> bool {
        if !self.has_criteria() {
            return true;
        }
        match st.and_then(|t| Timestamp::try_from(t).ok()) {
            Some(ts) => self.matches_date(TimeZone::system().to_datetime(ts).date()),
            None => false,
        }
    }
}

/// Uma busca usa o mesmo fuso em todas as threads. Dias locais não têm duração fixa.
#[derive(Clone, Debug)]
pub(super) enum DateFilter {
    Any,
    Bounds {
        start: Option<Timestamp>,
        end: Option<Timestamp>,
    },
    Calendar(DateRange, TimeZone),
}

impl DateFilter {
    pub(super) fn compile(
        range: DateRange,
        zone: &LazyCell<TimeZone, impl FnOnce() -> TimeZone>,
    ) -> Self {
        if !range.has_criteria() {
            return Self::Any;
        }
        let midnight = |day: Date| {
            zone.to_ambiguous_timestamp(day.at(0, 0, 0, 0))
                .unambiguous()
        };
        let start = range.after.map(midnight).transpose();
        let end = range
            .before
            .map(|day| midnight(day.tomorrow()?))
            .transpose();
        match (start, end) {
            (Ok(start), Ok(end)) => Self::Bounds { start, end },
            // Mudança de horário à meia-noite ou data fora dos limites de Timestamp.
            _ => Self::Calendar(range, (**zone).clone()),
        }
    }

    pub(super) fn matches_system_time(&self, time: Option<SystemTime>) -> bool {
        if matches!(self, Self::Any) {
            return true;
        }
        let Some(ts) = time.and_then(|t| Timestamp::try_from(t).ok()) else {
            return false;
        };
        match self {
            Self::Any => true,
            Self::Bounds { start, end } => {
                start.is_none_or(|a| ts >= a) && end.is_none_or(|b| ts < b)
            }
            Self::Calendar(range, zone) => range.matches_date(zone.to_datetime(ts).date()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn local_day_bounds_cover_short_long_and_skipped_midnights() {
        for (zone, day) in [
            ("America/New_York", Date::constant(2024, 3, 10)),
            ("America/New_York", Date::constant(2024, 11, 3)),
            ("America/Sao_Paulo", Date::constant(2018, 11, 4)),
        ] {
            let tz = TimeZone::get(zone).unwrap();
            let dates = DateRange::new(Some(day), Some(day));
            let filter = DateFilter::compile(dates, &LazyCell::new(|| tz.clone()));
            let noon = tz.to_timestamp(day.at(12, 0, 0, 0)).unwrap();
            for offset in -18..=18 {
                let ts = Timestamp::from_second(noon.as_second() + offset * 3600).unwrap();
                assert_eq!(
                    filter.matches_system_time(Some(SystemTime::try_from(ts).unwrap())),
                    tz.to_datetime(ts).date() == day
                );
            }
            assert!(!filter.matches_system_time(None));
        }
    }
}
