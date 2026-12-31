//! Só fragmentos constantes entram no SQL. Nomes e termos são parâmetros literais.
use super::*;
use jiff::tz::TimeZone;
use rusqlite::{Row, params_from_iter, types::Value};

fn words(text: &str) -> Result<Vec<String>> {
    let terms: Vec<_> = text.split_whitespace().take(33).map(fold).collect();
    if terms.len() > 32 {
        return Err(t!("Use até 32 termos de busca.", "Use up to 32 search terms.").into());
    }
    Ok(terms)
}

fn conditions(q: &Filter) -> Result<(String, Vec<Value>)> {
    let mut terms = Vec::new();
    let mut args = Vec::new();
    let mut add = |sql: &str, value: i64| {
        terms.push(sql.to_string());
        args.push(Value::Integer(value));
    };
    if let Some(kind) = q.kind {
        add("kind=?", kind as i64);
    }
    if let Some(outcome) = q.outcome {
        add("outcome=?", outcome as i64);
    }
    if let Some(context) = q.context {
        add("context=?", context as i64);
    }
    if let Some(bytes) = q.min_bytes {
        add("bytes>=?", bytes.try_into()?);
    }
    if q.dates.has_criteria() {
        q.dates.validate(t!("conclusão", "completion"))?;
        let zone = TimeZone::system();
        let midnight =
            |d: jiff::civil::Date| zone.to_ambiguous_timestamp(d.at(0, 0, 0, 0)).compatible();
        if let Some(d) = q.dates.after {
            add("finished>=?", midnight(d)?.as_millisecond());
        }
        if let Some(d) = q.dates.before
            && let Ok(next) = d.tomorrow()
        {
            add("finished<?", midnight(next)?.as_millisecond());
        }
    }
    for word in words(&q.text)? {
        let scope = match q.scope {
            Some(Part::Target) => {
                args.push(Value::Integer(Part::Target as i64));
                args.push(Value::Integer(Part::Output as i64));
                " AND part IN (?,?)"
            }
            Some(part) => {
                args.push(Value::Integer(part as i64));
                " AND part=?"
            }
            None => "",
        };
        terms.push(format!("EXISTS(SELECT 1 FROM line WHERE operation_id=operation.id{scope} AND instr(folded,?)>0)"));
        args.push(Value::Text(word));
    }
    let clause = if terms.is_empty() {
        String::new()
    } else {
        format!(" WHERE {}", terms.join(" AND "))
    };
    Ok((clause, args))
}

fn summary(row: &Row<'_>) -> rusqlite::Result<Summary> {
    let time = |col: usize| {
        let ms: i64 = row.get(col)?;
        Timestamp::from_millisecond(ms)
            .map_err(|_| rusqlite::Error::IntegralValueOutOfRange(col, ms))
    };
    Ok(Summary {
        id: row.get(0)?,
        kind: row.get(1)?,
        context: row.get(2)?,
        outcome: row.get(3)?,
        started: time(4)?,
        finished: time(5)?,
        elapsed: Duration::from_micros(row.get(6)?),
        first: row.get(7)?,
        target: row.get(8)?,
        origins: row.get(9)?,
        files: row.get(10)?,
        folders: row.get(11)?,
        bytes: row.get(12)?,
        error_count: row.get(13)?,
    })
}

fn clamp_page(request: usize, total: usize) -> usize {
    request.min(total.saturating_sub(1) / PAGE_SIZE)
}

impl Store {
    pub(in crate::app::history) fn list(
        &mut self,
        query: &Filter,
        number: usize,
    ) -> Result<Page<Summary>> {
        let (condition, mut args) = conditions(query)?;
        let order = match query.order {
            Order::Recent => "finished DESC, id DESC",
            Order::Oldest => "finished, id",
            Order::Largest => "bytes DESC, id DESC",
            Order::Longest => "elapsed_us DESC, id DESC",
            Order::Fastest => {
                "CASE WHEN kind IN (1,2,4) AND bytes>0 THEN 1.0*bytes/elapsed_us END DESC, id DESC"
            }
        };
        let tx = self.0.transaction()?;
        let high_id = tx.query_row("SELECT coalesce(max(id),0) FROM operation", [], |r| {
            r.get(0)
        })?;
        let total = tx.query_row(
            &format!("SELECT count(*) FROM operation{condition}"),
            params_from_iter(&args),
            |r| r.get(0),
        )?;
        let number = clamp_page(number, total);
        args.push(Value::Integer(PAGE_SIZE as i64));
        args.push(Value::Integer((number * PAGE_SIZE) as i64));
        let sql = format!("SELECT id,kind,context,outcome,started,finished,elapsed_us,first,target,
            origins,files,folders,bytes,errors FROM operation{condition} ORDER BY {order} LIMIT ? OFFSET ?");
        let items = tx
            .prepare(&sql)?
            .query_map(params_from_iter(&args), summary)?
            .collect::<rusqlite::Result<_>>()?;
        tx.commit()?;
        Ok(Page {
            items,
            total,
            number,
            high_id,
        })
    }

    pub(in crate::app::history) fn details(
        &mut self,
        id: i64,
        number: usize,
        text: &str,
    ) -> Result<Page<Line>> {
        let mut args = vec![Value::Integer(id)];
        let mut condition = String::from("WHERE operation_id=?");
        for word in words(text)? {
            condition.push_str(" AND instr(folded,?)>0");
            args.push(Value::Text(word));
        }
        let tx = self.0.transaction()?;
        let total = tx.query_row(
            &format!("SELECT count(*) FROM line {condition}"),
            params_from_iter(&args),
            |r| r.get(0),
        )?;
        let exists = total > 0
            || tx.query_row(
                "SELECT EXISTS(SELECT 1 FROM operation WHERE id=?)",
                [id],
                |r| r.get::<_, bool>(0),
            )?;
        let number = clamp_page(number, total);
        args.push(Value::Integer(PAGE_SIZE as i64));
        args.push(Value::Integer((number * PAGE_SIZE) as i64));
        let items = tx
            .prepare(&format!(
                "SELECT part,value FROM line {condition} ORDER BY seq LIMIT ? OFFSET ?",
            ))?
            .query_map(params_from_iter(&args), |r| {
                Ok(Line {
                    part: r.get(0)?,
                    value: r.get(1)?,
                })
            })?
            .collect::<rusqlite::Result<_>>()?;
        tx.commit()?;
        Ok(Page {
            items,
            total,
            number,
            high_id: if exists { id } else { 0 },
        })
    }
}
