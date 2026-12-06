//! Three-way merge for a headless sync. The same rules as `src/merge.ts`.
//!
//! Lists of records with an `id` are matched by id. A record that only has `mod` keeps the 0.5.0
//! rules. A record that carries `_fuwa` uses the version vector, so a clock set ahead cannot win.
//! With no shared base, both sides' records are kept and the newer `mod` wins an id that appears twice.
//! `_fp` is not part of the document.

use serde_json::{Map, Value};
use std::collections::BTreeMap;

pub fn merge_documents(
    base: Option<&Value>,
    mine: &Value,
    theirs: &Value,
    lists: &[&str],
) -> Value {
    let mine = strip_fp(mine);
    let theirs = strip_fp(theirs);
    let base_owned = base.map(strip_fp);
    let base = base_owned.as_ref();
    let (Some(mine_o), Some(theirs_o)) = (mine.as_object(), theirs.as_object()) else {
        return if mine.is_object() {
            mine
        } else {
            Value::Object(Map::new())
        };
    };
    let base_o = base.and_then(Value::as_object);
    let mut out = Map::new();
    let mut keys: Vec<&String> = mine_o.keys().chain(theirs_o.keys()).collect();
    keys.sort();
    keys.dedup();
    for k in keys {
        if is_list(k, lists, base_o, mine_o, theirs_o) {
            let mb = base_o.map(|b| as_rows(b.get(k)));
            let mm = as_rows(mine_o.get(k));
            let tt = as_rows(theirs_o.get(k));
            let rows = if rows_clocked(mb.as_deref())
                || rows_clocked(Some(&mm))
                || rows_clocked(Some(&tt))
            {
                merge_list_clocked(mb.as_deref(), &mm, &tt)
            } else {
                merge_list(mb.as_deref(), &mm, &tt)
            };
            out.insert(
                k.clone(),
                Value::Array(rows.into_iter().map(Value::Object).collect()),
            );
        } else if base_o.is_some() {
            if let Some(v) = pick(
                base_o.and_then(|b| b.get(k)),
                mine_o.get(k),
                theirs_o.get(k),
                true,
            ) {
                out.insert(k.clone(), v);
            }
        } else if let Some(v) = mine_o.get(k).or_else(|| theirs_o.get(k)) {
            out.insert(k.clone(), v.clone());
        }
    }
    Value::Object(out)
}

fn strip_fp(v: &Value) -> Value {
    let mut c = v.clone();
    if let Some(o) = c.as_object_mut() {
        o.remove("_fp");
    }
    c
}

fn is_list(
    key: &str,
    lists: &[&str],
    base: Option<&Map<String, Value>>,
    mine: &Map<String, Value>,
    theirs: &Map<String, Value>,
) -> bool {
    if !lists.is_empty() {
        return lists.contains(&key);
    }
    let present: Vec<&Value> = [
        base.and_then(|b| b.get(key)),
        mine.get(key),
        theirs.get(key),
    ]
    .into_iter()
    .flatten()
    .collect();
    if present.is_empty() {
        return false;
    }
    present.iter().all(|v| is_id_list(v))
}

fn is_id_list(v: &Value) -> bool {
    v.as_array().is_some_and(|a| {
        a.iter().all(|item| {
            item.as_object()
                .and_then(|o| o.get("id"))
                .and_then(Value::as_str)
                .is_some()
        })
    })
}

fn as_rows(v: Option<&Value>) -> Vec<Map<String, Value>> {
    let Some(a) = v.and_then(Value::as_array) else {
        return Vec::new();
    };
    a.iter()
        .filter_map(|item| {
            let o = item.as_object()?;
            o.get("id").and_then(Value::as_str)?;
            Some(o.clone())
        })
        .collect()
}

fn rows_clocked(rows: Option<&[Map<String, Value>]>) -> bool {
    rows.is_some_and(|rows| {
        rows.iter()
            .any(|r| r.get("_fuwa").is_some_and(Value::is_object))
    })
}

fn num(v: Option<&Value>) -> f64 {
    v.and_then(Value::as_f64).unwrap_or(0.0)
}

fn pick(
    base: Option<&Value>,
    mine: Option<&Value>,
    theirs: Option<&Value>,
    mine_wins: bool,
) -> Option<Value> {
    if json_eq(mine, theirs) {
        return mine.cloned();
    }
    if json_eq(mine, base) {
        return theirs.cloned();
    }
    if json_eq(theirs, base) {
        return mine.cloned();
    }
    if let (Some(m), Some(t)) = (mine, theirs) {
        if let (Some(mo), Some(to)) = (m.as_object(), t.as_object()) {
            return Some(Value::Object(merge_object(
                base.and_then(Value::as_object),
                mo,
                to,
                mine_wins,
            )));
        }
    }
    if mine_wins {
        mine.cloned()
    } else {
        theirs.cloned()
    }
}

fn json_eq(a: Option<&Value>, b: Option<&Value>) -> bool {
    match (a, b) {
        (None, None) => true,
        (Some(a), Some(b)) => a == b,
        _ => false,
    }
}

fn merge_object(
    base: Option<&Map<String, Value>>,
    mine: &Map<String, Value>,
    theirs: &Map<String, Value>,
    mine_wins: bool,
) -> Map<String, Value> {
    let mut keys: Vec<&String> = mine.keys().chain(theirs.keys()).collect();
    keys.sort();
    keys.dedup();
    let mut out = Map::new();
    for k in keys {
        if let Some(v) = pick(
            base.and_then(|b| b.get(k)),
            mine.get(k),
            theirs.get(k),
            mine_wins,
        ) {
            out.insert(k.clone(), v);
        }
    }
    out
}

fn merge_item(
    base: Option<&Map<String, Value>>,
    mine: &Map<String, Value>,
    theirs: &Map<String, Value>,
) -> Map<String, Value> {
    let mine_wins = num(mine.get("mod")) >= num(theirs.get("mod"));
    if base.is_none() {
        return if mine_wins {
            mine.clone()
        } else {
            theirs.clone()
        };
    }
    let mut out = merge_object(base, mine, theirs, mine_wins);
    let m = num(mine.get("mod")).max(num(theirs.get("mod")));
    if m != 0.0 {
        out.insert("mod".into(), json_num(m));
    } else {
        out.remove("mod");
    }
    out
}

fn merge_list(
    base: Option<&[Map<String, Value>]>,
    mine: &[Map<String, Value>],
    theirs: &[Map<String, Value>],
) -> Vec<Map<String, Value>> {
    let b = index(base.unwrap_or(&[]));
    let m = index(mine);
    let t = index(theirs);
    let mut out = Vec::new();
    let keep = |id: &str| -> Option<Map<String, Value>> {
        let bm = b.get(id);
        let mm = m.get(id);
        let tm = t.get(id);
        if let (Some(mm), Some(tm)) = (mm, tm) {
            return Some(merge_item(bm, mm, tm));
        }
        let only = mm.or(tm)?;
        if base.is_some() {
            if let Some(bm) = bm {
                return if bm == only { None } else { Some(only.clone()) };
            }
        }
        Some(only.clone())
    };
    for row in mine {
        if let Some(id) = row_id(row) {
            if let Some(r) = keep(&id) {
                out.push(r);
            }
        }
    }
    for row in theirs {
        let Some(id) = row_id(row) else { continue };
        if m.contains_key(&id) {
            continue;
        }
        if let Some(r) = keep(&id) {
            out.push(r);
        }
    }
    out
}

fn index(rows: &[Map<String, Value>]) -> BTreeMap<String, Map<String, Value>> {
    let mut m = BTreeMap::new();
    for row in rows {
        if let Some(id) = row_id(row) {
            m.insert(id, row.clone());
        }
    }
    m
}

fn row_id(row: &Map<String, Value>) -> Option<String> {
    row.get("id").and_then(Value::as_str).map(str::to_string)
}

fn json_num(n: f64) -> Value {
    if n.fract() == 0.0 && n.abs() < (i64::MAX as f64) {
        Value::from(n as i64)
    } else {
        serde_json::Number::from_f64(n)
            .map(Value::Number)
            .unwrap_or(Value::from(0))
    }
}

/* ---------- version vectors ---------- */

#[derive(Clone, Debug)]
struct Stamp {
    v: BTreeMap<String, i64>,
    by: String,
    w: i64,
}

fn as_i64(v: &Value) -> Option<i64> {
    v.as_i64()
        .or_else(|| v.as_u64().and_then(|n| i64::try_from(n).ok()))
        .or_else(|| v.as_f64().map(|n| n as i64))
}

fn parse_stamp(v: &Value) -> Option<Stamp> {
    let o = v.as_object()?;
    let mut map = BTreeMap::new();
    if let Some(vv) = o.get("v").and_then(Value::as_object) {
        for (k, n) in vv {
            if let Some(i) = as_i64(n) {
                map.insert(k.clone(), i);
            }
        }
    }
    Some(Stamp {
        v: map,
        by: o
            .get("by")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string(),
        w: o.get("w").and_then(as_i64).unwrap_or(0),
    })
}

fn stamp_json(s: &Stamp) -> Value {
    let v = Map::from_iter(s.v.iter().map(|(k, n)| (k.clone(), Value::from(*n))));
    serde_json::json!({ "v": Value::Object(v), "by": s.by, "w": s.w })
}

fn stamp_eq(a: &Stamp, b: &Stamp) -> bool {
    a.by == b.by && a.w == b.w && a.v == b.v
}

fn dominates(a: &Stamp, b: &Stamp) -> bool {
    let mut keys = a.v.keys().chain(b.v.keys()).collect::<Vec<_>>();
    keys.sort();
    keys.dedup();
    let mut strict = false;
    for k in keys {
        let av = a.v.get(k).copied().unwrap_or(0);
        let bv = b.v.get(k).copied().unwrap_or(0);
        if av < bv {
            return false;
        }
        if av > bv {
            strict = true;
        }
    }
    strict
}

fn real_device(s: &Stamp) -> bool {
    !s.by.is_empty() && !s.by.starts_with('_')
}

fn later_stamp(a: &Stamp, b: &Stamp) -> Stamp {
    if dominates(a, b) {
        return a.clone();
    }
    if dominates(b, a) {
        return b.clone();
    }
    let ar = real_device(a);
    let br = real_device(b);
    if ar != br {
        return if ar { a.clone() } else { b.clone() };
    }
    if a.by != b.by {
        return if a.by > b.by { a.clone() } else { b.clone() };
    }
    if a.w != b.w {
        return if a.w > b.w { a.clone() } else { b.clone() };
    }
    a.clone()
}

fn o_later(win: &Stamp, o: &Stamp) -> bool {
    if dominates(o, win) {
        return true;
    }
    if dominates(win, o) {
        return false;
    }
    let ar = real_device(win);
    let br = real_device(o);
    if ar != br {
        return br;
    }
    if win.by != o.by {
        return o.by > win.by;
    }
    if win.w != o.w {
        return o.w > win.w;
    }
    false
}

fn fuwa<'a>(row: &'a Map<String, Value>) -> Option<&'a Map<String, Value>> {
    row.get("_fuwa").and_then(Value::as_object)
}

fn item_stamp(row: &Map<String, Value>) -> Stamp {
    if let Some(was) = fuwa(row).and_then(|f| f.get("was")).and_then(parse_stamp) {
        return was;
    }
    let mut carried = -1i64;
    if let Some(rev) = fuwa(row)
        .and_then(|f| f.get("rev"))
        .and_then(Value::as_object)
    {
        for s in rev.values() {
            if let Some(stamp) = parse_stamp(s) {
                if let Some(m) = stamp.v.get("_mod") {
                    carried = carried.max(*m);
                }
            }
        }
    }
    if carried >= 0 {
        let mut v = BTreeMap::new();
        v.insert("_mod".into(), carried);
        return Stamp {
            v,
            w: carried,
            by: String::new(),
        };
    }
    let m = num(row.get("mod")) as i64;
    let mut v = BTreeMap::new();
    v.insert("_mod".into(), m);
    Stamp {
        v,
        w: m,
        by: String::new(),
    }
}

fn stamp_key(s: &Stamp) -> String {
    let body: Vec<String> = s.v.iter().map(|(k, n)| format!("{k}:{n}")).collect();
    format!("{}\0{}\0{}", s.by, s.w, body.join(","))
}

fn join_stamp(a: Option<&Stamp>, b: Option<&Stamp>) -> Option<Stamp> {
    match (a, b) {
        (None, None) => None,
        (Some(a), None) => Some(a.clone()),
        (None, Some(b)) => Some(b.clone()),
        (Some(a), Some(b)) => Some(later_stamp(a, b)),
    }
}

fn join_dels(a: &[Stamp], b: &[Stamp]) -> Vec<Stamp> {
    let all: Vec<Stamp> = a.iter().chain(b.iter()).cloned().collect();
    let mut kept = Vec::new();
    for (i, s) in all.iter().enumerate() {
        let drop = all
            .iter()
            .enumerate()
            .any(|(j, o)| i != j && (dominates(o, s) || (j < i && stamp_eq(o, s))));
        if !drop {
            kept.push(s.clone());
        }
    }
    kept.sort_by(|x, y| stamp_key(x).cmp(&stamp_key(y)));
    kept
}

struct Ver {
    s: Stamp,
    v: Value,
}

fn field_versions(row: &Map<String, Value>, key: &str) -> Vec<Ver> {
    let mut out = Vec::new();
    if let Some(val) = row.get(key) {
        let s = fuwa(row)
            .and_then(|f| f.get("rev"))
            .and_then(Value::as_object)
            .and_then(|r| r.get(key))
            .and_then(parse_stamp)
            .or_else(|| fuwa(row).and_then(|f| f.get("was")).and_then(parse_stamp))
            .unwrap_or_else(|| item_stamp(row));
        out.push(Ver { s, v: val.clone() });
    }
    if let Some(alts) = fuwa(row)
        .and_then(|f| f.get("alt"))
        .and_then(Value::as_object)
        .and_then(|a| a.get(key))
        .and_then(Value::as_array)
    {
        for a in alts {
            if let Some(s) = a.get("s").and_then(parse_stamp) {
                out.push(Ver {
                    s,
                    v: a.get("v").cloned().unwrap_or(Value::Null),
                });
            }
        }
    }
    out
}

fn covered(dels: &[Stamp], stamp: &Stamp) -> bool {
    dels.iter().any(|d| dominates(d, stamp))
}

fn stable_val(v: &Value) -> String {
    match v {
        Value::Array(a) => {
            let parts: Vec<String> = a.iter().map(stable_val).collect();
            format!("[{}]", parts.join(","))
        }
        Value::Object(o) => {
            let mut keys: Vec<&String> = o.keys().collect();
            keys.sort();
            let parts: Vec<String> = keys
                .iter()
                .filter_map(|k| {
                    o.get(*k).map(|val| {
                        format!(
                            "{}:{}",
                            serde_json::to_string(k).unwrap_or_default(),
                            stable_val(val)
                        )
                    })
                })
                .collect();
            format!("{{{}}}", parts.join(","))
        }
        other => other.to_string(),
    }
}

fn reduce_field(vers: Vec<Ver>, dels: &[Stamp]) -> (Option<Ver>, Vec<Ver>) {
    let live: Vec<Ver> = vers.into_iter().filter(|x| !covered(dels, &x.s)).collect();
    let mut kept = Vec::new();
    for (i, x) in live.iter().enumerate() {
        let drop = live.iter().enumerate().any(|(j, o)| {
            i != j && (dominates(&o.s, &x.s) || (j < i && stamp_eq(&o.s, &x.s) && o.v == x.v))
        });
        if !drop {
            kept.push(Ver {
                s: x.s.clone(),
                v: x.v.clone(),
            });
        }
    }
    if kept.is_empty() {
        return (None, Vec::new());
    }
    let mut win_at = 0;
    for i in 1..kept.len() {
        let win = &kept[win_at];
        let o = &kept[i];
        if win.s.v == o.s.v && win.s.by == o.s.by {
            if stable_val(&o.v) > stable_val(&win.v) {
                win_at = i;
            }
            continue;
        }
        if o_later(&win.s, &o.s) {
            win_at = i;
        }
    }
    let win = kept.remove(win_at);
    kept.sort_by(|a, b| stamp_key(&a.s).cmp(&stamp_key(&b.s)));
    (Some(win), kept)
}

fn dels_of(row: &Map<String, Value>) -> Vec<Stamp> {
    fuwa(row)
        .and_then(|f| f.get("del"))
        .and_then(Value::as_array)
        .map(|a| a.iter().filter_map(parse_stamp).collect())
        .unwrap_or_default()
}

fn gone_stamp(row: &Map<String, Value>) -> Stamp {
    let mut v = item_stamp(row).v;
    let fold = |v: &mut BTreeMap<String, i64>, s: &Stamp| {
        for (k, n) in &s.v {
            v.entry(k.clone())
                .and_modify(|e| *e = (*e).max(*n))
                .or_insert(*n);
        }
    };
    if let Some(rev) = fuwa(row)
        .and_then(|f| f.get("rev"))
        .and_then(Value::as_object)
    {
        for s in rev.values().filter_map(parse_stamp) {
            fold(&mut v, &s);
        }
    }
    if let Some(alt) = fuwa(row)
        .and_then(|f| f.get("alt"))
        .and_then(Value::as_object)
    {
        for group in alt.values().filter_map(Value::as_array) {
            for a in group {
                if let Some(s) = a.get("s").and_then(parse_stamp) {
                    fold(&mut v, &s);
                }
            }
        }
    }
    for d in dels_of(row) {
        fold(&mut v, &d);
    }
    let gone = v.get("_gone").copied().unwrap_or(0) + 1;
    v.insert("_gone".into(), gone);
    Stamp {
        v,
        w: num(row.get("mod")) as i64,
        by: "_gone".into(),
    }
}

fn tomb(row: &Map<String, Value>) -> Map<String, Value> {
    let del = join_dels(&dels_of(row), &[gone_stamp(row)]);
    let mut meta = fuwa(row).cloned().unwrap_or_default();
    meta.insert(
        "del".into(),
        Value::Array(del.iter().map(stamp_json).collect()),
    );
    let mut out = Map::new();
    if let Some(id) = row.get("id") {
        out.insert("id".into(), id.clone());
    }
    out.insert("_fuwa".into(), Value::Object(meta));
    if row.get("mod").and_then(Value::as_f64).is_some() {
        out.insert("mod".into(), row.get("mod").cloned().unwrap_or(Value::Null));
    }
    out
}

fn merge_item_clocked(
    mine: &Map<String, Value>,
    theirs: &Map<String, Value>,
) -> Map<String, Value> {
    let mut keys: Vec<String> = mine.keys().chain(theirs.keys()).cloned().collect();
    for row in [mine, theirs] {
        if let Some(rev) = fuwa(row)
            .and_then(|f| f.get("rev"))
            .and_then(Value::as_object)
        {
            keys.extend(rev.keys().cloned());
        }
        if let Some(alt) = fuwa(row)
            .and_then(|f| f.get("alt"))
            .and_then(Value::as_object)
        {
            keys.extend(alt.keys().cloned());
        }
    }
    keys.sort();
    keys.dedup();
    let mut out = Map::new();
    if let Some(id) = mine.get("id").or_else(|| theirs.get("id")) {
        out.insert("id".into(), id.clone());
    }
    let mut rev = Map::new();
    let mut alt = Map::new();
    let del = join_dels(&dels_of(mine), &dels_of(theirs));
    for k in &keys {
        if k == "id" || k == "mod" || k == "_fuwa" {
            continue;
        }
        let mut vers = field_versions(mine, k);
        vers.extend(field_versions(theirs, k));
        let (win, extras) = reduce_field(vers, &del);
        let Some(win) = win else { continue };
        if win.v.is_null() {
            continue;
        }
        out.insert(k.clone(), win.v);
        rev.insert(k.clone(), stamp_json(&win.s));
        if !extras.is_empty() {
            let list = extras
                .into_iter()
                .map(|a| serde_json::json!({ "s": stamp_json(&a.s), "v": a.v }))
                .collect();
            alt.insert(k.clone(), Value::Array(list));
        }
    }
    let was = join_stamp(
        fuwa(mine)
            .and_then(|f| f.get("was"))
            .and_then(parse_stamp)
            .as_ref(),
        fuwa(theirs)
            .and_then(|f| f.get("was"))
            .and_then(parse_stamp)
            .as_ref(),
    );
    let mut meta = Map::new();
    if !rev.is_empty() {
        meta.insert("rev".into(), Value::Object(rev.clone()));
    }
    if !alt.is_empty() {
        meta.insert("alt".into(), Value::Object(alt));
    }
    if let Some(was) = &was {
        meta.insert("was".into(), stamp_json(was));
    }
    if !del.is_empty() {
        meta.insert(
            "del".into(),
            Value::Array(del.iter().map(stamp_json).collect()),
        );
    }
    if !meta.is_empty() {
        out.insert("_fuwa".into(), Value::Object(meta));
    }
    let mut walls = vec![
        num(mine.get("mod")),
        num(theirs.get("mod")),
        was.as_ref().map(|s| s.w as f64).unwrap_or(0.0),
    ];
    for s in rev.values().filter_map(parse_stamp) {
        walls.push(s.w as f64);
    }
    for d in &del {
        walls.push(d.w as f64);
    }
    let m = walls.into_iter().fold(0.0_f64, f64::max);
    if m != 0.0 {
        out.insert("mod".into(), json_num(m));
    }
    let kept = out.keys().any(|k| k != "id" && k != "mod" && k != "_fuwa");
    if kept {
        return out;
    }
    let mut stub = Map::new();
    if let Some(id) = out.get("id") {
        stub.insert("id".into(), id.clone());
    }
    let mut meta = Map::new();
    if let Some(was) = &was {
        meta.insert("was".into(), stamp_json(was));
    }
    if !del.is_empty() {
        meta.insert(
            "del".into(),
            Value::Array(del.iter().map(stamp_json).collect()),
        );
    }
    if !meta.is_empty() {
        stub.insert("_fuwa".into(), Value::Object(meta));
    }
    if let Some(m) = out.get("mod") {
        stub.insert("mod".into(), m.clone());
    }
    stub
}

fn merge_list_clocked(
    base: Option<&[Map<String, Value>]>,
    mine: &[Map<String, Value>],
    theirs: &[Map<String, Value>],
) -> Vec<Map<String, Value>> {
    let b = index(base.unwrap_or(&[]));
    let m = index(mine);
    let t = index(theirs);
    let mut ids: Vec<String> = b.keys().chain(m.keys()).chain(t.keys()).cloned().collect();
    ids.sort();
    ids.dedup();
    let mut out = Vec::new();
    for id in ids {
        let bm = b.get(&id);
        let mut mm = m.get(&id).cloned();
        let mut tm = t.get(&id).cloned();
        if base.is_some() {
            if let Some(bm) = bm {
                if mm.is_none() && tm.is_some() {
                    mm = Some(tomb(bm));
                }
                if tm.is_none() && mm.is_some() {
                    tm = Some(tomb(bm));
                }
            }
        }
        match (mm, tm) {
            (None, None) => {
                if let Some(bm) = bm {
                    out.push(tomb(bm));
                }
            }
            (Some(mm), Some(tm)) => out.push(merge_item_clocked(&mm, &tm)),
            (Some(only), None) | (None, Some(only)) => out.push(only),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn merge(base: Option<Value>, mine: Value, theirs: Value) -> Value {
        merge_documents(base.as_ref(), &mine, &theirs, &["items"])
    }

    #[test]
    fn keeps_adds_deletes_and_both_field_edits() {
        let base = json!({"items":[{"id":"a","title":"A"},{"id":"b","title":"B"}]});
        let out = merge(
            Some(base.clone()),
            json!({"items":[{"id":"a","title":"A"},{"id":"m","title":"M"}]}),
            json!({"items":[{"id":"a","title":"A"},{"id":"b","title":"B"},{"id":"t","title":"T"}]}),
        );
        let ids: Vec<&str> = out["items"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|r| r["id"].as_str())
            .collect();
        assert_eq!(ids, vec!["a", "m", "t"]);

        let deleted = merge(
            Some(base.clone()),
            json!({"items":[{"id":"a","title":"A"}]}),
            json!({"items":[{"id":"a","title":"A"},{"id":"b","title":"B"}]}),
        );
        assert_eq!(deleted["items"].as_array().unwrap().len(), 1);

        let changed = merge(
            Some(json!({"items":[{"id":"b","title":"B"}]})),
            json!({"items":[]}),
            json!({"items":[{"id":"b","title":"B2","mod":5}]}),
        );
        assert_eq!(changed["items"][0]["title"], "B2");

        let fields = merge(
            Some(json!({"items":[{"id":"a","title":"A","color":"pink","mod":1}]})),
            json!({"items":[{"id":"a","title":"A!","color":"pink","mod":2}]}),
            json!({"items":[{"id":"a","title":"A","color":"blue","mod":3}]}),
        );
        assert_eq!(fields["items"][0]["title"], "A!");
        assert_eq!(fields["items"][0]["color"], "blue");
        assert_eq!(fields["items"][0]["mod"], 3);

        assert_eq!(
            merge(
                Some(json!({"items":[{"id":"a","title":"A","mod":1}]})),
                json!({"items":[{"id":"a","title":"mine","mod":2}]}),
                json!({"items":[{"id":"a","title":"theirs","mod":3}]})
            )["items"][0]["title"],
            "theirs"
        );
        assert_eq!(
            merge(
                Some(json!({"items":[{"id":"a","title":"A","mod":1}]})),
                json!({"items":[{"id":"a","title":"mine","mod":4}]}),
                json!({"items":[{"id":"a","title":"theirs","mod":3}]})
            )["items"][0]["title"],
            "mine"
        );

        let first = merge(
            None,
            json!({"items":[{"id":"a","title":"A","mod":1},{"id":"x","title":"X"}]}),
            json!({"items":[{"id":"a","title":"A2","mod":2},{"id":"y","title":"Y"}]}),
        );
        assert_eq!(first["items"][0]["title"], "A2");
        assert_eq!(first["items"].as_array().unwrap().len(), 3);

        let settings = merge(
            Some(json!({"items":[],"settings":{"a":1,"b":1}})),
            json!({"items":[],"settings":{"a":2,"b":1}}),
            json!({"items":[],"settings":{"a":1,"b":3}}),
        );
        assert_eq!(settings["settings"]["a"], 2);
        assert_eq!(settings["settings"]["b"], 3);

        let removed = merge(
            Some(json!({"items":[{"id":"a","done":5}]})),
            json!({"items":[{"id":"a"}]}),
            json!({"items":[{"id":"a","done":5}]}),
        );
        assert!(removed["items"][0].get("done").is_none());
    }

    #[test]
    fn a_version_vector_keeps_both_edits_and_a_delete() {
        let was = json!({"v":{"_mod":1},"by":"","w":1});
        let phone = json!({"v":{"_mod":1,"phone":1},"by":"phone","w":10});
        let pc = json!({"v":{"_mod":1,"pc":1},"by":"pc","w":20});
        let left = json!({"items":[{"id":"a","title":"B","color":"red","mod":10,"_fuwa":{"was":was,"rev":{"title":phone}}}]});
        let right = json!({"items":[{"id":"a","title":"A","color":"blue","mod":20,"_fuwa":{"was":{"v":{"_mod":1},"by":"","w":1},"rev":{"color":pc}}}]});
        let base = json!({"items":[{"id":"a","title":"A","color":"red","mod":1}]});
        let out = merge(Some(base), left, right);
        assert_eq!(out["items"][0]["title"], "B");
        assert_eq!(out["items"][0]["color"], "blue");

        let gone = json!({"items":[{"id":"a","mod":50,"_fuwa":{"was":{"v":{"_mod":1},"by":"","w":1},"del":[{"v":{"_mod":1,"phone":1},"by":"phone","w":50}]}}]});
        let old = json!({"items":[{"id":"a","title":"A","color":"red","mod":1}]});
        let buried = merge(None, gone, old);
        assert!(buried["items"][0].get("title").is_none());
        assert_eq!(buried["items"][0]["id"], "a");
    }

    #[test]
    fn an_empty_list_spec_still_merges_id_lists_and_drops_the_fingerprint() {
        let out = merge_documents(
            Some(&json!({"items":[{"id":"a","title":"A"}],"_fp":"nope"})),
            &json!({"items":[{"id":"a","title":"mine","mod":2}],"_fp":"aa"}),
            &json!({"items":[{"id":"a","title":"theirs","mod":1}],"_fp":"bb"}),
            &[],
        );
        assert_eq!(out["items"][0]["title"], "mine");
        assert!(out.get("_fp").is_none());
    }
}
