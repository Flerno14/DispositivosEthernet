use super::*;
use roxmltree::{Document, Node};
use std::io::{Cursor, Read};
const LIMIT: u64 = 4 * 1024 * 1024;
type Table = Vec<(usize, Vec<String>)>;
const BAD: &str = "Use uma única aba XLSX simples, sem fórmulas, ou um CSV UTF-8.";
pub(super) fn read(path: &str) -> Result<Vec<Row>, String> {
    let mut buf = Vec::new();
    std::fs::File::open(path)
        .and_then(|f| f.take(LIMIT + 1).read_to_end(&mut buf))
        .map_err(|_| "Não foi possível ler a planilha.")?;
    if buf.len() > LIMIT as usize {
        return Err("O arquivo excede 4 MB.".into());
    }
    let table = if path.to_ascii_lowercase().ends_with(".xlsx") {
        xlsx(buf)?
    } else if path.to_ascii_lowercase().ends_with(".csv") {
        csv_rows(&buf)?
    } else {
        return Err(BAD.into());
    };
    parse(table)
}
fn csv_rows(buf: &[u8]) -> Result<Table, String> {
    let head = buf.split(|&x| x == b'\n').next().unwrap_or_default();
    let delim = if head.contains(&b';') { b';' } else { b',' };
    let mut rd = csv::ReaderBuilder::new()
        .delimiter(delim)
        .has_headers(false)
        .from_reader(buf);
    let mut rows = vec![];
    for r in rd.records() {
        let r = r.map_err(|e| {
            format!(
                "CSV inválido perto da linha {}. Confira colunas e UTF-8.",
                e.position().map_or(0, |p| p.line())
            )
        })?;
        if r.len() > 6 || rows.len() > 256 {
            return Err("Limite de 256 equipamentos e seis colunas.".into());
        }
        rows.push((
            r.position().unwrap().line() as usize,
            r.iter().map(str::to_owned).collect(),
        ))
    }
    Ok(rows)
}
fn xml(data: &str) -> Result<Document<'_>, String> {
    Document::parse_with_options(
        data,
        roxmltree::ParsingOptions {
            nodes_limit: 100000,
            ..Default::default()
        },
    )
    .map_err(|_| BAD.into())
}
fn text(n: Node<'_, '_>) -> String {
    n.descendants()
        .filter(|c| c.tag_name().name() == "t")
        .filter_map(|c| c.text())
        .collect()
}
fn xlsx(buf: Vec<u8>) -> Result<Table, String> {
    let mut z = zip::ZipArchive::new(Cursor::new(buf)).map_err(|_| BAD)?;
    if z.len() > 256
        || z.file_names()
            .filter(|s| s.starts_with("xl/worksheets/") && s.ends_with(".xml"))
            .count()
            != 1
    {
        return Err(BAD.into());
    }
    let shared = z.file_names().any(|s| s == "xl/sharedStrings.xml");
    let mut load = |name: &str| -> Result<String, String> {
        let mut data = String::new();
        z.by_name(name)
            .map_err(|_| BAD)?
            .take(LIMIT + 1)
            .read_to_string(&mut data)
            .map_err(|_| BAD)?;
        if data.len() > LIMIT as usize {
            return Err(BAD.into());
        }
        Ok(data)
    };
    let mut strings = vec![];
    if shared {
        let s = load("xl/sharedStrings.xml")?;
        for n in xml(&s)?
            .descendants()
            .filter(|c| c.tag_name().name() == "si")
        {
            let v = text(n);
            if v.len() > 512 {
                return Err(BAD.into());
            }
            strings.push(v)
        }
    }
    let s = load("xl/worksheets/sheet1.xml")?;
    let doc = xml(&s)?;
    let mut rows = vec![];
    for row in doc.descendants().filter(|c| c.tag_name().name() == "row") {
        let num: usize = row.attribute("r").and_then(|s| s.parse().ok()).ok_or(BAD)?;
        if num == 0
            || rows
                .last()
                .is_some_and(|(last, _): &(usize, Vec<String>)| *last >= num)
        {
            return Err(BAD.into());
        }
        let mut fields = vec![];
        for c in row.children().filter(|c| c.tag_name().name() == "c") {
            let pos = c.attribute("r").ok_or(BAD)?;
            let col = pos
                .as_bytes()
                .first()
                .copied()
                .filter(|v| matches!(v, b'A'..=b'F'))
                .ok_or(BAD)?;
            if pos[1..] != num.to_string()
                || fields.len() > (col - b'A') as usize
                || c.children().any(|n| n.tag_name().name() == "f")
            {
                return Err(BAD.into());
            }
            fields.resize((col - b'A') as usize, String::new());
            let val = c
                .children()
                .find(|n| n.tag_name().name() == "v")
                .and_then(|n| n.text())
                .unwrap_or("");
            fields.push(match c.attribute("t").unwrap_or("n") {
                "s" => strings
                    .get(val.parse::<usize>().map_err(|_| BAD)?)
                    .ok_or(BAD)?
                    .clone(),
                "inlineStr" => text(c),
                "str" | "n" => val.into(),
                _ => return Err(BAD.into()),
            });
        }
        if fields.iter().any(|s| !s.trim().is_empty()) {
            rows.push((num, fields))
        }
        if rows.len() > 257 {
            return Err("Limite de 256 equipamentos.".into());
        }
    }
    Ok(rows)
}
pub(super) fn parse(table: Table) -> Result<Vec<Row>, String> {
    let mut rows = table.into_iter();
    let (_, head) = rows.next().ok_or("Arquivo vazio.")?;
    let keys = ["mac", "novo ip", "mascara", "gateway", "apelido", "serie"];
    let mut cols = [None; 6];
    for (i, h) in head.iter().enumerate() {
        let name = h.trim().to_lowercase().replace('á', "a").replace('é', "e");
        let idx = keys
            .iter()
            .position(|k| *k == name)
            .ok_or("Coluna desconhecida. Use o modelo sem incluir credenciais.")?;
        if cols[idx].replace(i).is_some() {
            return Err("Coluna duplicada.".into());
        }
    }
    if cols[..4].contains(&None) {
        return Err("Obrigatório incluir MAC, Novo IP, Máscara e Gateway.".into());
    }
    let mut out = vec![];
    for (line, fields) in rows {
        if fields.iter().all(|f| f.trim().is_empty()) {
            continue;
        }
        if fields.len() > head.len()
            || fields.iter().any(|f| {
                f.len() > 512
                    || f.chars().any(char::is_control)
                    || f.trim().starts_with(['=', '+', '-', '@'])
            })
        {
            return Err(format!("Linha {line} contém dados inválidos ou fórmula."));
        }
        let get = |k: usize| {
            cols[k]
                .and_then(|i| fields.get(i))
                .map_or("", |s| s.trim())
                .to_owned()
        };
        let mac = get(0);
        out.push(Row {
            line,
            mac: favorites::normalized_mac(&mac).unwrap_or(mac),
            ip: get(1),
            mask: get(2),
            gateway: get(3),
            alias: get(4),
            serial: get(5),
            ..Default::default()
        });
    }
    if out.is_empty() {
        return Err("Preencha ao menos uma linha do modelo.".into());
    }
    Ok(out)
}
