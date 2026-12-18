//! BEG-066 — Codificación JSON única de los adaptadores JSON-RPC.
//!
//! Criterio de diseño: módulo nuevo mínimo `jsonwire`, sin
//! dependencias. Antes, el servidor MCP (`mcp.rs`, BEG-020), el
//! cliente ACP (`acp.rs`, BEG-023) y el cliente MCP (`mcpclient.rs`,
//! BEG-021) mantenían cada uno su copia idéntica de
//! `render`/`render_into` y tomaban `Json`, `json_string` y
//! `parse_json` del anfitrión de pestaña (`tabhost.rs`, BEG-007):
//! un cambio de serialización había que probarlo en tres sitios y
//! dependía de un módulo de navegador. Ahora el tipo, el parser, el
//! escapado, el renderizador y los sobres JSON-RPC viven aquí una
//! sola vez, y `tabhost` solo los consume.
//!
//! Semántica intacta (sin cambios de protocolo): mismo parser
//! (profundidad máxima 32, surrogates `\uD800..\uE000` rechazados,
//! controles crudos en cadena rechazados), mismo escapado, mismos
//! números (enteros sin parte fraccionaria en `[-9e15, 9e15]`, el
//! resto con `Display` de `f64`), mismo orden de campos (el orden
//! del `Vec` de cada objeto) y mismos sobres `result`/`error`.
//!
//! Único cambio de coste: el renderizador escapa escribiendo
//! directo en el búfer de salida, sin la `String` intermedia por
//! cadena o clave que cada copia hacía con `json_string`. La
//! salida es byte a byte la misma (ver tests de corpus).

#[derive(Debug, Clone, PartialEq)]
pub enum Json {
    Null,
    Bool(bool),
    Num(f64),
    Str(String),
    Arr(Vec<Json>),
    Obj(Vec<(String, Json)>),
}

impl Json {
    pub fn as_object(&self) -> Option<&[(String, Json)]> {
        match self {
            Json::Obj(o) => Some(o),
            _ => None,
        }
    }
}

pub fn obj_get<'a>(obj: &'a [(String, Json)], key: &str) -> Option<&'a Json> {
    obj.iter().find(|(k, _)| k == key).map(|(_, v)| v)
}

pub fn obj_get_str<'a>(obj: &'a [(String, Json)], key: &str) -> Option<&'a str> {
    match obj_get(obj, key) {
        Some(Json::Str(s)) => Some(s.as_str()),
        _ => None,
    }
}

pub fn obj_get_bool(obj: &[(String, Json)], key: &str) -> Option<bool> {
    match obj_get(obj, key) {
        Some(Json::Bool(b)) => Some(*b),
        _ => None,
    }
}

pub fn obj_get_int(obj: &[(String, Json)], key: &str) -> Option<i64> {
    match obj_get(obj, key) {
        Some(Json::Num(n))
            if n.fract() == 0.0 && *n >= i64::MIN as f64 && *n <= i64::MAX as f64 =>
        {
            Some(*n as i64)
        }
        _ => None,
    }
}

pub fn obj_get_str_array(obj: &[(String, Json)], key: &str) -> Option<Vec<String>> {
    match obj_get(obj, key) {
        Some(Json::Arr(items)) => {
            let mut out = Vec::with_capacity(items.len());
            for item in items {
                match item {
                    Json::Str(s) => out.push(s.clone()),
                    _ => return None,
                }
            }
            Some(out)
        }
        _ => None,
    }
}

pub fn keys_subset(obj: &[(String, Json)], allowed: &[&str]) -> bool {
    obj.iter().all(|(k, _)| allowed.contains(&k.as_str()))
}

pub fn json_string(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    escape_into(&mut out, s);
    out
}

/// Escapa `s` como contenido de una cadena JSON escribiendo directo
/// en `out` (las mismas reglas que [`json_string`], sin búfer
/// intermedio): comillas, barra, `\n`, `\r` y `\t` cortos; el
/// resto de controles como `\u00XX` en minúsculas. U+007F..U+009F
/// también son `char::is_control` y viajan como `\uXXXX`.
fn escape_into(out: &mut String, s: &str) {
    out.push('"');
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if c.is_control() => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
}

pub fn parse_json(text: &str) -> Result<Json, ()> {
    let bytes = text.as_bytes();
    let mut pos = 0usize;
    let value = parse_value(bytes, &mut pos, 0)?;
    skip_ws(bytes, &mut pos);
    if pos != bytes.len() {
        return Err(());
    }
    Ok(value)
}

fn skip_ws(b: &[u8], pos: &mut usize) {
    while *pos < b.len() && matches!(b[*pos], b' ' | b'\t' | b'\n' | b'\r') {
        *pos += 1;
    }
}

fn parse_value(b: &[u8], pos: &mut usize, depth: usize) -> Result<Json, ()> {
    if depth > 32 {
        return Err(());
    }
    skip_ws(b, pos);
    match b.get(*pos) {
        Some(b'{') => {
            *pos += 1;
            let mut obj = Vec::new();
            skip_ws(b, pos);
            if b.get(*pos) == Some(&b'}') {
                *pos += 1;
                return Ok(Json::Obj(obj));
            }
            loop {
                skip_ws(b, pos);
                let key = parse_string(b, pos)?;
                skip_ws(b, pos);
                if b.get(*pos) != Some(&b':') {
                    return Err(());
                }
                *pos += 1;
                let value = parse_value(b, pos, depth + 1)?;
                obj.push((key, value));
                skip_ws(b, pos);
                match b.get(*pos) {
                    Some(b',') => *pos += 1,
                    Some(b'}') => {
                        *pos += 1;
                        break;
                    }
                    _ => return Err(()),
                }
            }
            Ok(Json::Obj(obj))
        }
        Some(b'[') => {
            *pos += 1;
            let mut arr = Vec::new();
            skip_ws(b, pos);
            if b.get(*pos) == Some(&b']') {
                *pos += 1;
                return Ok(Json::Arr(arr));
            }
            loop {
                arr.push(parse_value(b, pos, depth + 1)?);
                skip_ws(b, pos);
                match b.get(*pos) {
                    Some(b',') => *pos += 1,
                    Some(b']') => {
                        *pos += 1;
                        break;
                    }
                    _ => return Err(()),
                }
            }
            Ok(Json::Arr(arr))
        }
        Some(b'"') => Ok(Json::Str(parse_string(b, pos)?)),
        Some(b't') => parse_lit(b, pos, "true", Json::Bool(true)),
        Some(b'f') => parse_lit(b, pos, "false", Json::Bool(false)),
        Some(b'n') => parse_lit(b, pos, "null", Json::Null),
        Some(c) if *c == b'-' || c.is_ascii_digit() => parse_number(b, pos),
        _ => Err(()),
    }
}

fn parse_lit(b: &[u8], pos: &mut usize, lit: &str, value: Json) -> Result<Json, ()> {
    if b[*pos..].starts_with(lit.as_bytes()) {
        *pos += lit.len();
        Ok(value)
    } else {
        Err(())
    }
}

fn parse_number(b: &[u8], pos: &mut usize) -> Result<Json, ()> {
    let start = *pos;
    if b.get(*pos) == Some(&b'-') {
        *pos += 1;
    }
    while *pos < b.len() && b[*pos].is_ascii_digit() {
        *pos += 1;
    }
    if b.get(*pos) == Some(&b'.') {
        *pos += 1;
        while *pos < b.len() && b[*pos].is_ascii_digit() {
            *pos += 1;
        }
    }
    if matches!(b.get(*pos), Some(b'e') | Some(b'E')) {
        *pos += 1;
        if matches!(b.get(*pos), Some(b'+') | Some(b'-')) {
            *pos += 1;
        }
        while *pos < b.len() && b[*pos].is_ascii_digit() {
            *pos += 1;
        }
    }
    let text = std::str::from_utf8(&b[start..*pos]).map_err(|_| ())?;
    text.parse::<f64>().map(Json::Num).map_err(|_| ())
}

fn parse_string(b: &[u8], pos: &mut usize) -> Result<String, ()> {
    if b.get(*pos) != Some(&b'"') {
        return Err(());
    }
    *pos += 1;
    let mut out = String::new();
    loop {
        let c = *b.get(*pos).ok_or(())?;
        match c {
            b'"' => {
                *pos += 1;
                return Ok(out);
            }
            b'\\' => {
                *pos += 1;
                let esc = *b.get(*pos).ok_or(())?;
                *pos += 1;
                match esc {
                    b'"' => out.push('"'),
                    b'\\' => out.push('\\'),
                    b'/' => out.push('/'),
                    b'b' => out.push('\u{0008}'),
                    b'f' => out.push('\u{000c}'),
                    b'n' => out.push('\n'),
                    b'r' => out.push('\r'),
                    b't' => out.push('\t'),
                    b'u' => {
                        let mut code = 0u32;
                        for _ in 0..4 {
                            let h = *b.get(*pos).ok_or(())?;
                            *pos += 1;
                            let digit = (h as char).to_digit(16).ok_or(())?;
                            code = code * 16 + digit;
                        }
                        // Los surrogates aislados no se aceptan: el
                        // protocolo solo necesita ASCII y rutas.
                        if (0xd800..0xe000).contains(&code) {
                            return Err(());
                        }
                        out.push(char::from_u32(code).ok_or(())?);
                    }
                    _ => return Err(()),
                }
            }
            0x00..=0x1f => return Err(()),
            _ => {
                // Copia un carácter UTF-8 completo.
                let rest = std::str::from_utf8(&b[*pos..]).map_err(|_| ())?;
                let ch = rest.chars().next().ok_or(())?;
                out.push(ch);
                *pos += ch.len_utf8();
            }
        }
    }
}

// ── Renderizador y sobres JSON-RPC ───────────────────────────────

/// Serializa un valor JSON. Los números enteros viajan sin parte
/// fraccionaria (`3`, nunca `3.0`) dentro de `[-9e15, 9e15]`; fuera
/// de ese rango manda el `Display` de `f64`, como hasta BEG-066.
/// El orden de cada objeto es el orden de su `Vec`.
pub fn render(value: &Json) -> String {
    let mut out = String::new();
    render_into(value, &mut out);
    out
}

fn render_into(value: &Json, out: &mut String) {
    match value {
        Json::Null => out.push_str("null"),
        Json::Bool(b) => out.push_str(if *b { "true" } else { "false" }),
        Json::Num(n) => {
            if n.fract() == 0.0 && *n >= -9.0e15 && *n <= 9.0e15 {
                out.push_str(&(*n as i64).to_string());
            } else {
                out.push_str(&format!("{n}"));
            }
        }
        Json::Str(s) => escape_into(out, s),
        Json::Arr(items) => {
            out.push('[');
            for (i, item) in items.iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                render_into(item, out);
            }
            out.push(']');
        }
        Json::Obj(fields) => {
            out.push('{');
            for (i, (key, val)) in fields.iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                escape_into(out, key);
                out.push(':');
                render_into(val, out);
            }
            out.push('}');
        }
    }
}

/// Sobre JSON-RPC de resultado: `jsonrpc`, `id`, `result` en ese
/// orden (el que ya usaban el servidor MCP en `render_result` y el
/// cliente ACP en `rpc_result_reply`, idénticos).
pub fn render_result(id: Json, result: Json) -> String {
    render(&Json::Obj(vec![
        ("jsonrpc".into(), Json::Str("2.0".into())),
        ("id".into(), id),
        ("result".into(), result),
    ]))
}

/// Sobre JSON-RPC de error: `jsonrpc`, `id`, `error:{code,message}`
/// en ese orden (el de `render_error` del servidor MCP).
pub fn render_error(id: Json, code: i64, message: &str) -> String {
    render(&Json::Obj(vec![
        ("jsonrpc".into(), Json::Str("2.0".into())),
        ("id".into(), id),
        (
            "error".into(),
            Json::Obj(vec![
                ("code".into(), Json::Num(code as f64)),
                ("message".into(), Json::Str(message.into())),
            ]),
        ),
    ]))
}

/// Sobre JSON-RPC de petición: `jsonrpc`, `id`, `method`, `params`
/// en ese orden (el de `rpc_request` del cliente ACP y de las
/// peticiones del cliente MCP).
pub fn render_request(id: i64, method: &str, params: Json) -> String {
    render(&Json::Obj(vec![
        ("jsonrpc".into(), Json::Str("2.0".into())),
        ("id".into(), Json::Num(id as f64)),
        ("method".into(), Json::Str(method.into())),
        ("params".into(), params),
    ]))
}

/// Sobre JSON-RPC de notificación (sin `id`): `jsonrpc`, `method`,
/// `params` en ese orden (el de `session/cancel` en ACP y de
/// `notifications/initialized` en el cliente MCP).
pub fn render_notification(method: &str, params: Json) -> String {
    render(&Json::Obj(vec![
        ("jsonrpc".into(), Json::Str("2.0".into())),
        ("method".into(), Json::Str(method.into())),
        ("params".into(), params),
    ]))
}

#[cfg(test)]
mod tests {
    use super::*;

    // Corpus único de BEG-066: el mismo conjunto de casos vale para
    // los tres adaptadores porque comparten este renderizador. Los
    // dorados fijan byte a byte la salida que cada copia producía
    // antes del refactor (verificado contra las tres copias).

    #[test]
    fn corpus_unicode_y_escapes() {
        let s =
            "ñandú € 🎉 \"comilla\" \\ barra\ttab\nsalto\rretorno\u{1}control\u{7f}del\u{85}fin";
        let esperado = "\"ñandú € 🎉 \\\"comilla\\\" \\\\ barra\\ttab\\nsalto\\rretorno\\u0001control\\u007fdel\\u0085fin\"";
        assert_eq!(render(&Json::Str(s.into())), esperado);
        assert_eq!(json_string(s), esperado);
    }

    #[test]
    fn corpus_numeros_y_limites() {
        assert_eq!(render(&Json::Num(3.0)), "3");
        assert_eq!(render(&Json::Num(-7.0)), "-7");
        assert_eq!(render(&Json::Num(0.0)), "0");
        assert_eq!(render(&Json::Num(-0.0)), "0");
        assert_eq!(render(&Json::Num(1.5)), "1.5");
        assert_eq!(render(&Json::Num(123456789.25)), "123456789.25");
        // Borde del rango entero: dentro, sin fracción; fuera, Display.
        assert_eq!(render(&Json::Num(9.0e15)), "9000000000000000");
        assert_eq!(render(&Json::Num(-9.0e15)), "-9000000000000000");
        assert_eq!(render(&Json::Num(1.0e16)), "10000000000000000");
    }

    #[test]
    fn corpus_orden_vacios_y_duplicados() {
        assert_eq!(render(&Json::Obj(vec![])), "{}");
        assert_eq!(render(&Json::Arr(vec![])), "[]");
        assert_eq!(
            render(&Json::Obj(vec![
                ("b".into(), Json::Num(1.0)),
                ("a".into(), Json::Str("x".into())),
                ("b".into(), Json::Bool(true)),
            ])),
            "{\"b\":1,\"a\":\"x\",\"b\":true}"
        );
        assert_eq!(
            render(&Json::Arr(vec![
                Json::Null,
                Json::Obj(vec![("k\n".into(), Json::Arr(vec![Json::Num(-2.0)]))]),
            ])),
            "[null,{\"k\\n\":[-2]}]"
        );
    }

    #[test]
    fn corpus_sobres_json_rpc() {
        assert_eq!(
            render_result(Json::Num(9.0), Json::Obj(vec![])),
            "{\"jsonrpc\":\"2.0\",\"id\":9,\"result\":{}}"
        );
        assert_eq!(
            render_result(Json::Str("abc-1".into()), Json::Null),
            "{\"jsonrpc\":\"2.0\",\"id\":\"abc-1\",\"result\":null}"
        );
        assert_eq!(
            render_error(Json::Null, -32700, "parse error"),
            "{\"jsonrpc\":\"2.0\",\"id\":null,\"error\":{\"code\":-32700,\"message\":\"parse error\"}}"
        );
        assert_eq!(
            render_request(
                2,
                "session/prompt",
                Json::Obj(vec![("sessionId".into(), Json::Str("s-1".into()))]),
            ),
            "{\"jsonrpc\":\"2.0\",\"id\":2,\"method\":\"session/prompt\",\"params\":{\"sessionId\":\"s-1\"}}"
        );
        assert_eq!(
            render_notification(
                "session/cancel",
                Json::Obj(vec![("sessionId".into(), Json::Str("s-1".into()))]),
            ),
            "{\"jsonrpc\":\"2.0\",\"method\":\"session/cancel\",\"params\":{\"sessionId\":\"s-1\"}}"
        );
    }

    #[test]
    fn corpus_parser_limites_e_ida_y_vuelta() {
        let v = parse_json("{\"a\": 1, \"b\": [true, null, \"ñ\"], \"c\": 1.5}").unwrap();
        assert_eq!(render(&v), "{\"a\":1,\"b\":[true,null,\"ñ\"],\"c\":1.5}");
        // `1e2` se lee como 100.0 y se escribe como entero `100`.
        assert_eq!(render(&parse_json("1e2").unwrap()), "100");
        assert_eq!(render(&parse_json("-0").unwrap()), "0");
        // Profundidad acotada: 40 anidados se rechazan, 10 no.
        let hondo = format!("{}{}", "[".repeat(40), "]".repeat(40));
        assert!(parse_json(&hondo).is_err());
        let justo = format!("{}1{}", "[".repeat(10), "]".repeat(10));
        assert!(parse_json(&justo).is_ok());
        // Surrogates y controles crudos en cadena: rechazados.
        assert!(parse_json("\"\\ud800\"").is_err());
        assert!(parse_json("\"a\u{1}b\"").is_err());
        assert!(parse_json("{\"a\":1} resto").is_err());
        assert!(parse_json("").is_err());
    }
}
