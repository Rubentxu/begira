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
//!
//! BEG-095: `parse_string` recorre cada segmento plano una sola
//! vez. Antes validaba con `from_utf8` todo el resto del documento
//! por cada carácter ordinario, así que parsear una captura de
//! pantalla costaba el cuadrado del tamaño. Ahora el segmento
//! entre escapes se valida y se copia una vez (cada byte pertenece
//! a exactamente un segmento) y el contrato de escapes y errores
//! es el mismo: la entrada es `&str`, luego todo segmento es
//! UTF-8 válido, y toda entrada inválida sigue dando `Err(())`.

// BEG-117:DECLARATIONS-BEGIN — Declaraciones explícitas de las
// cotas del wire (fuente de verdad consumida por el parser y el
// renderizador de abajo y leída por generar-contratos.mjs). Cambiar
// un valor aquí cambia el wire y exige regenerar docs/contratos.md;
// renombrar la función que aplica la cota no cambia el documento
// (su etiqueta declarada vive en WIRE_BOUNDS).
pub const MAX_PARSE_DEPTH: usize = 32;
pub const SURROGATE_MIN: u32 = 0xd800;
pub const SURROGATE_MAX: u32 = 0xe000;
pub const MAX_SAFE_INTEGER: f64 = 9.0e15;
/// Cotas documentadas: constante y etiqueta declarada de la función
/// que la aplica.
pub const WIRE_BOUNDS: &[(&str, &str)] = &[
    ("MAX_PARSE_DEPTH", "parse_value"),
    ("SURROGATE_RANGE", "parse_string"),
    ("MAX_SAFE_INTEGER", "render_into"),
];
// BEG-117:DECLARATIONS-END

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
    if depth > MAX_PARSE_DEPTH {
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

/// Copia al destino el segmento plano `b[start..end]` de una
/// cadena (el texto entre la comilla de apertura o un escape y la
/// comilla de cierre o el siguiente escape), validándolo como
/// UTF-8 una sola vez. Los segmentos de una cadena particionan
/// su contenido: cada byte se valida y se copia exactamente una
/// vez a lo largo de todo el parseo (BEG-095).
fn push_segment(out: &mut String, b: &[u8], start: usize, end: usize) -> Result<(), ()> {
    if start < end {
        out.push_str(std::str::from_utf8(&b[start..end]).map_err(|_| ())?);
    }
    Ok(())
}

fn parse_string(b: &[u8], pos: &mut usize) -> Result<String, ()> {
    if b.get(*pos) != Some(&b'"') {
        return Err(());
    }
    *pos += 1;
    let mut out = String::new();
    // Inicio del segmento plano pendiente de copiar. Todo byte
    // desde la apertura ya pertenece o bien a este segmento o
    // bien a uno ya copiado al procesar un escape; ninguno se
    // vuelve a examinar como carácter.
    let mut segment_start = *pos;
    loop {
        let c = *b.get(*pos).ok_or(())?;
        match c {
            b'"' => {
                push_segment(&mut out, b, segment_start, *pos)?;
                *pos += 1;
                return Ok(out);
            }
            b'\\' => {
                push_segment(&mut out, b, segment_start, *pos)?;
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
                        if (SURROGATE_MIN..SURROGATE_MAX).contains(&code) {
                            return Err(());
                        }
                        out.push(char::from_u32(code).ok_or(())?);
                    }
                    _ => return Err(()),
                }
                segment_start = *pos;
            }
            0x00..=0x1f => return Err(()),
            _ => {
                // Byte ordinario (incluidos los de continuación
                // UTF-8, que nunca son `"`/`\`/control): queda
                // dentro del segmento en curso y se validará y
                // copiará solo al cerrar el segmento.
                *pos += 1;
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
            if n.fract() == 0.0 && *n >= -MAX_SAFE_INTEGER && *n <= MAX_SAFE_INTEGER {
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

    #[test]
    fn corpus_cadena_por_segmentos_una_pasada() {
        // BEG-095: los segmentos planos entre escapes (incluidos
        // los vacíos entre escapes consecutivos y el unicode junto
        // a cada borde) componen la misma cadena que el lector
        // anterior, carácter a carácter.
        assert_eq!(
            parse_json("\"ñ€\\n🎉\\\"\\\\\"").unwrap(),
            Json::Str("ñ€\n🎉\"\\".into())
        );
        assert_eq!(
            parse_json(r#""\n\n\t€\u0061🎉""#).unwrap(),
            Json::Str("\n\n\t€a🎉".into())
        );
        assert_eq!(parse_json("\"\"").unwrap(), Json::Str(String::new()));
        assert_eq!(parse_json(r#""ab\"""#).unwrap(), Json::Str("ab\"".into()));
        // Una cadena larga de pantalla (unicode + escapes en cada
        // repetición) sobrevive a render→parse→render byte a byte,
        // y el documento continúa tras ella: clave y valor largos
        // no desplazan lo que sigue.
        let unit = "ñandú € 🎉 \"comilla\" \\ barra\ttab café — ";
        let mut larga = String::new();
        while larga.len() < 70_000 {
            larga.push_str(unit);
        }
        let texto = render(&Json::Obj(vec![
            (larga.clone(), Json::Str(larga.clone())),
            (
                "despues".into(),
                Json::Arr(vec![Json::Num(1.0), Json::Num(2.0)]),
            ),
        ]));
        let parsed = parse_json(&texto).unwrap();
        assert_eq!(render(&parsed), texto);
        let obj = parsed.as_object().unwrap();
        assert_eq!(obj_get_str(obj, "despues"), None);
        assert_eq!(
            obj_get(obj, "despues"),
            Some(&Json::Arr(vec![Json::Num(1.0), Json::Num(2.0)]))
        );
        assert_eq!(obj_get(obj, &larga), Some(&Json::Str(larga.clone())));
    }

    #[test]
    fn corpus_errores_tras_segmento_largo() {
        // BEG-095: los errores no dependen de que el segmento ya
        // copiado sea largo o unicode: control crudo, escape
        // inválido, `\u` incompleto o surrogate tras un segmento
        // siguen siendo `Err(())`, igual que sin segmento previo.
        let prefijo = "ñandú € 🎉 ".repeat(200);
        assert!(parse_json(&format!("\"{prefijo}\u{1}\"")).is_err());
        assert!(parse_json(&format!("\"{prefijo}\t\"")).is_err());
        assert!(parse_json(&format!(r#""{prefijo}\x""#)).is_err());
        assert!(parse_json(&format!(r#""{prefijo}\u12""#)).is_err());
        assert!(parse_json(&format!(r#""{prefijo}\u12xz""#)).is_err());
        assert!(parse_json(&format!(r#""{prefijo}\ud800""#)).is_err());
        assert!(parse_json(&format!(r#""{prefijo}\ud83d\ude00""#)).is_err());
        assert!(parse_json(&format!("\"{prefijo}")).is_err());
        assert!(parse_json(&format!(r#""{prefijo}\""#)).is_err());
        // Y el mismo prefijo bien cerrado sí parsea.
        let bien = format!("\"{prefijo}fin\"");
        assert_eq!(
            parse_json(&bien).unwrap(),
            Json::Str(format!("{prefijo}fin"))
        );
    }
}
