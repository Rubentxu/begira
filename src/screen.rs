//! Proyección VT de la salida de una PTY: modelo de pantalla acotado
//! (BEG-002) del que se sirven las instantáneas y los diffs por filas.
//!
//! Solo se alimenta de bytes de **salida** de la PTY (los que el hijo
//! escribe). La dirección de entrada (lo tecleado hacia la PTY) nunca
//! entra en este modelo: ver `pty.rs` (ECHO desactivado al nacer y sin
//! ningún camino de escritura desde los clientes). Tampoco se expone
//! argv ni entorno: el modelo no los conoce.
//!
//! **Zona no depurable (definición concreta).** Las secuencias de
//! cadena opaca DCS (`ESC P`), APC (`ESC _`), PM (`ESC ^`) y SOS
//! (`ESC X`) —gráficos tipo kitty/sixel, hyperlinks no textuales—
//! cuyo significado visual no interpretamos pausan la proyección:
//! se descarta la cadena, la pantalla y el cursor quedan congelados
//! tal cual, `paused=true` con su `pause_reason`, y toda salida
//! posterior se descarta hasta que una de estas dos cosas reanuda:
//! un reseteo completo (`ESC c`, RIS) o la salida de la pantalla
//! alternativa (`1049l`/`1047l`/`47l` estando en ella). Es un fallo
//! cerrado (*fail-closed*): ante lo que no sabemos leer, la vista se
//! congela y se marca, nunca inventa texto.
//!
//! BEG-081: el RIS (`ESC c`) es la frontera íntegra que acredita
//! una resincronización: borra la rejilla y lo retenido
//! deja de importar para las vistas futuras. La pantalla solo
//! cuenta las resincronizaciones (`resyncs`); acreditar la época
//! ante la cola es trabajo del consumidor (ver `pressure.rs`).
//!
//! **Subconjunto VT interpretado.** Texto Unicode (anchura 0 para
//! marcas combinantes/joins, 2 para rangos anchos CJK/emoji, 1 en el
//! resto; aproximación documentada a `wcwidth`), CR/LF/BS/TAB,
//! cursor (A B C D E F G H f d), borrados (J K X), inserción y
//! borrado de líneas/columnas (L M P @), scroll (S T) y márgenes
//! DECSTBM (r), guardar/restaurar cursor (ESC 7/8, CSI s/u, modo
//! 1048), pantalla alternativa (47/1047/1049: al salir se restaura
//! la principal y, con 1049, su cursor), modos 25 (visibilidad del
//! cursor), 7 (autowrap con retardo en la última columna) y 4
//! (inserción), charset DEC especial (`ESC ( 0`), DECALN (`ESC # 8`),
//! REP (`CSI b`), OSC consumido sin exponer su carga (p. ej. el
//! portapapeles de OSC 52 nunca entra en la vista) y SGR consumido
//! (la vista es solo texto: los atributos no se exponen).
//!
//! **Límites.** No se interpretan: origen DEC (modo 6), otros
//! conjuntos de caracteres/shift (SI/SO), C1 como introducibles,
//! atributos SGR, ni ratio de píxeles. Todo CSI/ESC no reconocido se
//! consume sin pausa (solo las cadenas opacas pausan); una CSI que
//! supera `MAX_CSI_BYTES` de parámetros se descarta entera y se
//! cuenta (`dropped_csi_sequences`, BEG-109). Los clientes
//! nunca reciben secuencias de control: el JSON escapa cualquier
//! control que pudiera colarse en una celda (defensa en profundidad).

/// Cursor guardado (DEC 7/8, 1048 y retorno de pantalla alternativa).
#[derive(Clone, Copy)]
struct SavedCursor {
    x: usize,
    y: usize,
    wrap_pending: bool,
    charset_dec: bool,
}

impl Default for SavedCursor {
    fn default() -> Self {
        SavedCursor {
            x: 0,
            y: 0,
            wrap_pending: false,
            charset_dec: false,
        }
    }
}

/// Bytes máximos de parámetros+intermedios de una CSI (BEG-109):
/// una secuencia más larga es basura de un emisor desbocado y se
/// descarta entera (contada en `dropped_csi_sequences`), sin
/// aplicación parcial ni crecimiento indefinido del búfer.
pub const MAX_CSI_BYTES: usize = 64;

/// Estado del analizador de secuencias.
#[derive(Clone, Copy, PartialEq, Eq)]
enum State {
    Ground,
    Esc,
    /// `ESC` + intermedios (0x20-0x2F); guarda el primero (`#`, `%`…).
    EscInter(char),
    Csi,
    /// CSI que superó `MAX_CSI_BYTES`: se consume sin acumular
    /// hasta su byte final (BEG-109).
    CsiDiscard,
    Osc,
    OscEsc,
    /// Cadena opaca (DCS/APC/PM/SOS) en curso; la proyección está pausada.
    Str,
    StrEsc,
    /// `ESC (` / `)` / `*` / `+`: falta el carácter de designación.
    Charset(char),
}

/// Posición y visibilidad del cursor de la pantalla proyectada.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CursorPos {
    pub x: usize,
    pub y: usize,
    pub visible: bool,
}

/// Instantánea completa de la pantalla en una generación dada.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Snapshot {
    pub gen: u64,
    /// RIS procesadas desde el nacimiento (BEG-081): cada una es
    /// una frontera íntegra sobre la que acreditar resincronización.
    pub resyncs: u64,
    /// Cambios de pantalla (principal↔alternativa) efectivos desde
    /// el nacimiento (BEG-087): al salir de la alternativa la
    /// principal restaurada es la misma rejilla de antes, pero la
    /// época de pantalla es otra; quien acredita evidencia (la
    /// guía) liga su marca a este contador para no contar lo
    /// restaurado como prueba nueva.
    pub switches: u64,
    /// CSI descartadas por superar `MAX_CSI_BYTES` (BEG-109).
    pub dropped_csi_sequences: u64,
    pub cols: usize,
    pub rows: usize,
    pub cursor: CursorPos,
    pub alt: bool,
    pub paused: bool,
    pub pause_reason: Option<&'static str>,
    pub lines: Vec<String>,
}

/// Fila modificada dentro de un diff.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ChangedRow {
    pub row: usize,
    pub text: String,
}

/// Resultado de pedir las filas modificadas desde una generación.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Diff {
    /// La base del cliente ya no sirve (nueva, invalidada por
    /// resize/cambio de pantalla/RIS/pausa, o por delante): debe
    /// aplicar esta instantánea completa.
    Snapshot(Snapshot),
    /// Solo las filas tocadas después de la generación del cliente.
    Changes {
        gen: u64,
        cols: usize,
        rows: usize,
        cursor: CursorPos,
        alt: bool,
        paused: bool,
        pause_reason: Option<&'static str>,
        changed: Vec<ChangedRow>,
    },
}

/// Pantalla VT proyectada de una PTY (grids principal y alternativa).
pub struct Screen {
    cols: usize,
    rows: usize,
    main_grid: Vec<Vec<String>>,
    alt_grid: Vec<Vec<String>>,
    alt_active: bool,
    cx: usize,
    cy: usize,
    wrap_pending: bool,
    autowrap: bool,
    insert_mode: bool,
    cursor_visible: bool,
    charset_dec: bool,
    dec_saved: SavedCursor,
    alt_return: SavedCursor,
    scroll_top: usize,
    scroll_bottom: usize,
    state: State,
    csi_raw: String,
    csi_inter: String,
    pending: Vec<u8>,
    paused: bool,
    pause_reason: Option<&'static str>,
    gen: u64,
    invalid_gen: u64,
    row_versions: Vec<u64>,
    dirty: Vec<bool>,
    invalidate_pending: bool,
    /// RIS procesadas (BEG-081); ver [`Snapshot::resyncs`].
    resyncs: u64,
    /// Cambios de pantalla efectivos (BEG-087); ver [`Snapshot::switches`].
    switches: u64,
    /// CSI descartadas por exceso de tamaño (BEG-109).
    dropped_csi_sequences: u64,
    last_printed: Option<(usize, usize)>,
    last_char: Option<char>,
}

fn blank_grid(cols: usize, rows: usize) -> Vec<Vec<String>> {
    vec![vec![" ".to_string(); cols]; rows]
}

fn clamp_dim(dim: usize) -> usize {
    dim.clamp(1, 1000)
}

impl Screen {
    /// Pantalla nueva de `cols`×`rows` (cada dimensión se acota a 1..=1000).
    pub fn new(cols: usize, rows: usize) -> Screen {
        let (cols, rows) = (clamp_dim(cols), clamp_dim(rows));
        Screen {
            cols,
            rows,
            main_grid: blank_grid(cols, rows),
            alt_grid: blank_grid(cols, rows),
            alt_active: false,
            cx: 0,
            cy: 0,
            wrap_pending: false,
            autowrap: true,
            insert_mode: false,
            cursor_visible: true,
            charset_dec: false,
            dec_saved: SavedCursor::default(),
            alt_return: SavedCursor::default(),
            scroll_top: 0,
            scroll_bottom: rows - 1,
            state: State::Ground,
            csi_raw: String::new(),
            csi_inter: String::new(),
            pending: Vec::new(),
            paused: false,
            pause_reason: None,
            gen: 0,
            invalid_gen: 0,
            row_versions: vec![0; rows],
            dirty: vec![false; rows],
            invalidate_pending: true,
            resyncs: 0,
            switches: 0,
            dropped_csi_sequences: 0,
            last_printed: None,
            last_char: None,
        }
    }

    #[allow(dead_code)]
    pub fn cols(&self) -> usize {
        self.cols
    }

    #[allow(dead_code)]
    pub fn rows(&self) -> usize {
        self.rows
    }

    #[allow(dead_code)]
    pub fn gen(&self) -> u64 {
        self.gen
    }

    #[allow(dead_code)]
    pub fn is_paused(&self) -> bool {
        self.paused
    }

    /// RIS procesadas desde el nacimiento (BEG-081). El consumidor
    /// acredita la resync ante la cola cuando este contador sube
    /// tras aplicar una entrega.
    pub fn resync_count(&self) -> u64 {
        self.resyncs
    }

    pub fn cursor(&self) -> CursorPos {
        CursorPos {
            x: self.cx,
            y: self.cy,
            visible: self.cursor_visible,
        }
    }

    fn grid(&self) -> &Vec<Vec<String>> {
        if self.alt_active {
            &self.alt_grid
        } else {
            &self.main_grid
        }
    }

    fn grid_mut(&mut self) -> &mut Vec<Vec<String>> {
        if self.alt_active {
            &mut self.alt_grid
        } else {
            &mut self.main_grid
        }
    }

    fn touch(&mut self, y: usize) {
        if y < self.rows {
            self.dirty[y] = true;
        }
    }

    fn touch_all(&mut self) {
        for y in 0..self.rows {
            self.dirty[y] = true;
        }
    }

    /// Alimenta la pantalla con un trozo de salida de la PTY.
    /// Los UTF-8 partidos entre trozos se recomponen; un byte inválido
    /// llega como U+FFFD. Al cerrar el trozo, si algo visible cambió
    /// (celdas, cursor, flags), la generación avanza una vez.
    pub fn feed_bytes(&mut self, bytes: &[u8]) {
        let before = (
            self.cx,
            self.cy,
            self.cursor_visible,
            self.alt_active,
            self.paused,
        );
        self.pending.extend_from_slice(bytes);
        loop {
            match std::str::from_utf8(&self.pending) {
                Ok(s) => {
                    let text = s.to_owned();
                    self.pending.clear();
                    for c in text.chars() {
                        self.process_char(c);
                    }
                    break;
                }
                Err(e) => {
                    let valid = e.valid_up_to();
                    let text = String::from_utf8_lossy(&self.pending[..valid]).into_owned();
                    for c in text.chars() {
                        self.process_char(c);
                    }
                    match e.error_len() {
                        Some(len) => {
                            self.process_char('\u{FFFD}');
                            self.pending.drain(..valid + len);
                        }
                        None => {
                            self.pending.drain(..valid);
                            break;
                        }
                    }
                }
            }
        }
        let after = (
            self.cx,
            self.cy,
            self.cursor_visible,
            self.alt_active,
            self.paused,
        );
        let any_dirty = self.dirty.iter().any(|d| *d);
        if any_dirty || before != after || self.invalidate_pending {
            self.gen += 1;
            for y in 0..self.rows {
                if self.dirty[y] {
                    self.row_versions[y] = self.gen;
                    self.dirty[y] = false;
                }
            }
            if self.invalidate_pending {
                self.invalid_gen = self.gen;
                self.invalidate_pending = false;
            }
        }
    }

    /// Atajo para pruebas y replay: alimenta texto ya decodificado.
    #[allow(dead_code)]
    pub fn feed_str(&mut self, text: &str) {
        self.feed_bytes(text.as_bytes());
    }

    fn process_char(&mut self, c: char) {
        // CAN/SUB abortan cualquier secuencia a medio construir.
        if c == '\u{18}' || c == '\u{1A}' {
            self.state = State::Ground;
            return;
        }
        match self.state {
            State::Ground => self.ground_char(c),
            State::Esc => self.esc_char(c),
            State::EscInter(prefix) => {
                if ('\u{30}'..='\u{7E}').contains(&c) {
                    if prefix == '#' && c == '8' && !self.paused {
                        self.decaln();
                    }
                    self.state = State::Ground;
                } else if !('\u{20}'..='\u{2F}').contains(&c) {
                    self.state = State::Ground;
                }
            }
            State::Charset(which) => {
                if which == '(' && !self.paused {
                    self.charset_dec = c == '0';
                }
                self.state = State::Ground;
            }
            State::Csi => self.csi_char(c),
            State::CsiDiscard => self.csi_discard_char(c),
            State::Osc => match c {
                '\u{7}' => self.state = State::Ground,
                '\u{1B}' => self.state = State::OscEsc,
                _ => {}
            },
            State::OscEsc => match c {
                '\\' => self.state = State::Ground,
                _ => {
                    self.state = State::Esc;
                    self.process_char(c);
                }
            },
            State::Str => {
                if c == '\u{1B}' {
                    self.state = State::StrEsc;
                }
            }
            State::StrEsc => match c {
                '\\' => self.state = State::Ground,
                _ => {
                    self.state = State::Esc;
                    self.process_char(c);
                }
            },
        }
    }

    fn ground_char(&mut self, c: char) {
        match c {
            '\u{1B}' => self.state = State::Esc,
            '\r' => {
                if !self.paused {
                    self.cx = 0;
                    self.wrap_pending = false;
                }
            }
            '\n' => {
                if !self.paused {
                    self.wrap_pending = false;
                    self.line_feed();
                }
            }
            '\u{8}' => {
                if !self.paused {
                    self.cx = self.cx.saturating_sub(1);
                    self.wrap_pending = false;
                }
            }
            '\t' => {
                if !self.paused {
                    self.wrap_pending = false;
                    let next = ((self.cx / 8) + 1) * 8;
                    self.cx = next.min(self.cols - 1);
                }
            }
            _ if c.is_control() => {}
            _ => {
                let c = if self.charset_dec { dec_special(c) } else { c };
                self.put_char(c);
            }
        }
    }

    fn esc_char(&mut self, c: char) {
        match c {
            '\u{1B}' => {}
            '[' => {
                self.csi_raw.clear();
                self.csi_inter.clear();
                self.state = State::Csi;
            }
            ']' => self.state = State::Osc,
            'P' => self.enter_opaque("dcs"),
            'X' => self.enter_opaque("sos"),
            '^' => self.enter_opaque("pm"),
            '_' => self.enter_opaque("apc"),
            '(' | ')' | '*' | '+' => self.state = State::Charset(c),
            'c' => self.reset_screen(),
            '7' => {
                if !self.paused {
                    self.dec_saved = self.save_cursor();
                }
                self.state = State::Ground;
            }
            '8' => {
                if !self.paused {
                    let s = self.dec_saved;
                    self.restore_cursor(s);
                }
                self.state = State::Ground;
            }
            'D' => {
                if !self.paused {
                    self.wrap_pending = false;
                    self.line_feed();
                }
                self.state = State::Ground;
            }
            'E' => {
                if !self.paused {
                    self.wrap_pending = false;
                    self.cx = 0;
                    self.line_feed();
                }
                self.state = State::Ground;
            }
            'M' => {
                if !self.paused {
                    self.wrap_pending = false;
                    self.reverse_index();
                }
                self.state = State::Ground;
            }
            '#' | '%' => self.state = State::EscInter(c),
            _ if ('\u{20}'..='\u{2F}').contains(&c) => self.state = State::EscInter(c),
            _ => self.state = State::Ground,
        }
    }

    /// Entra en una cadena opaca: pausa la proyección (ver la doc del
    /// módulo) y descarta su carga hasta ST/CAN/SUB.
    fn enter_opaque(&mut self, reason: &'static str) {
        if !self.paused {
            self.paused = true;
            self.pause_reason = Some(reason);
            self.invalidate_pending = true;
        }
        self.state = State::Str;
    }

    fn csi_char(&mut self, c: char) {
        match c {
            '\u{40}'..='\u{7E}' => {
                let fin = c;
                let raw = std::mem::take(&mut self.csi_raw);
                let inter = std::mem::take(&mut self.csi_inter);
                self.state = State::Ground;
                self.dispatch_csi(&raw, &inter, fin);
            }
            '\u{20}'..='\u{2F}' => {
                if self.csi_overflow() {
                    // El byte que rebasa se consume en el descarte.
                } else {
                    self.csi_inter.push(c);
                }
            }
            '\u{30}'..='\u{3F}' => {
                if self.csi_overflow() {
                    // El byte que rebasa se consume en el descarte.
                } else {
                    self.csi_raw.push(c);
                }
            }
            '\u{1B}' => self.state = State::Esc,
            _ => {}
        }
    }

    /// ¿La CSI en curso ya alcanzó `MAX_CSI_BYTES`? Al hacerlo la
    /// descarta entera (BEG-109): vacía los búferes, cuenta el
    /// descarte una vez y sigue consumiendo hasta el byte final
    /// sin aplicar nada. Nunca devuelve el búfer a dispatch.
    fn csi_overflow(&mut self) -> bool {
        if self.csi_raw.len() + self.csi_inter.len() < MAX_CSI_BYTES {
            return false;
        }
        self.csi_raw.clear();
        self.csi_inter.clear();
        self.dropped_csi_sequences += 1;
        self.state = State::CsiDiscard;
        true
    }

    /// Consumo de una CSI descartada por exceso: ESC aborta como
    /// en cualquier CSI; el byte final (0x40-0x7E) cierra sin
    /// aplicar; el resto se ignora sin acumular.
    fn csi_discard_char(&mut self, c: char) {
        match c {
            '\u{40}'..='\u{7E}' => self.state = State::Ground,
            '\u{1B}' => self.state = State::Esc,
            _ => {}
        }
    }

    fn dispatch_csi(&mut self, raw: &str, _inter: &str, fin: char) {
        let private = raw.starts_with('?');
        let body = raw.trim_start_matches(['?', '<', '>', '=']);
        let params: Vec<Option<i64>> = if body.is_empty() {
            Vec::new()
        } else {
            body.split(';')
                .map(|part| part.split(':').next().and_then(|h| h.parse::<i64>().ok()))
                .collect()
        };
        let param = |i: usize, def: usize| -> usize {
            params
                .get(i)
                .copied()
                .flatten()
                .filter(|v| *v > 0)
                .map(|v| v as usize)
                .unwrap_or(def)
        };
        let param1 = |i: usize| param(i, 1);
        // Pausada, solo la salida de la pantalla alternativa reanuda
        // (además del RIS, que va por ESC).
        let alt_off = fin == 'l'
            && private
            && params
                .iter()
                .flatten()
                .any(|v| matches!(v, 1049 | 1047 | 47));
        if self.paused && !alt_off {
            return;
        }
        match fin {
            'A' => {
                let n = param1(0);
                let floor = if self.cy >= self.scroll_top && self.cy <= self.scroll_bottom {
                    self.scroll_top
                } else {
                    0
                };
                self.cy = self.cy.saturating_sub(n).max(floor);
                self.wrap_pending = false;
            }
            'B' => {
                let n = param1(0);
                let ceil = if self.cy >= self.scroll_top && self.cy <= self.scroll_bottom {
                    self.scroll_bottom
                } else {
                    self.rows - 1
                };
                self.cy = (self.cy + n).min(ceil);
                self.wrap_pending = false;
            }
            'C' => {
                self.cx = (self.cx + param1(0)).min(self.cols - 1);
                self.wrap_pending = false;
            }
            'D' => {
                self.cx = self.cx.saturating_sub(param1(0));
                self.wrap_pending = false;
            }
            'E' => {
                let n = param1(0);
                for _ in 0..n {
                    self.line_feed();
                }
                self.cx = 0;
                self.wrap_pending = false;
            }
            'F' => {
                self.cy = self.cy.saturating_sub(param1(0));
                self.cx = 0;
                self.wrap_pending = false;
            }
            'G' => {
                self.cx = (param1(0) - 1).min(self.cols - 1);
                self.wrap_pending = false;
            }
            'H' | 'f' => {
                self.cy = (param1(0) - 1).min(self.rows - 1);
                self.cx = (param1(1) - 1).min(self.cols - 1);
                self.wrap_pending = false;
            }
            'd' => {
                self.cy = (param1(0) - 1).min(self.rows - 1);
                self.wrap_pending = false;
            }
            'J' => self.erase_display(param(0, 0)),
            'K' => self.erase_line(param(0, 0)),
            'L' => self.insert_lines(param1(0)),
            'M' => self.delete_lines(param1(0)),
            'P' => self.delete_chars(param1(0)),
            '@' => self.insert_blanks(param1(0)),
            'X' => self.erase_chars(param1(0)),
            'S' => {
                let n = param1(0);
                self.scroll_up_between(self.scroll_top, self.scroll_bottom, n);
            }
            'T' => {
                let n = param1(0);
                self.scroll_down_between(self.scroll_top, self.scroll_bottom, n);
            }
            'r' => {
                let top = param(0, 1).saturating_sub(1);
                let bottom = param(1, self.rows).saturating_sub(1);
                if top < bottom && bottom < self.rows {
                    self.scroll_top = top;
                    self.scroll_bottom = bottom;
                }
                self.cy = 0;
                self.cx = 0;
                self.wrap_pending = false;
            }
            's' => {
                if !private {
                    self.dec_saved = self.save_cursor();
                }
            }
            'u' => {
                if !raw.starts_with('>') {
                    let s = self.dec_saved;
                    self.restore_cursor(s);
                }
            }
            'b' => {
                if let Some(ch) = self.last_char {
                    let n = param1(0).min(self.cols * self.rows);
                    for _ in 0..n {
                        self.put_char(ch);
                    }
                }
            }
            'h' => self.handle_modes(&params, private, true),
            'l' => self.handle_modes(&params, private, false),
            _ => {}
        }
    }

    fn handle_modes(&mut self, params: &[Option<i64>], private: bool, set: bool) {
        for mode in params.iter().flatten() {
            match (*mode, private) {
                (1049, true) => self.switch_alt(set, 1049),
                (1047, true) => self.switch_alt(set, 1047),
                (47, true) => self.switch_alt(set, 47),
                (1048, true) => {
                    if self.paused {
                        continue;
                    }
                    if set {
                        self.dec_saved = self.save_cursor();
                    } else {
                        let s = self.dec_saved;
                        self.restore_cursor(s);
                    }
                }
                (25, true) => {
                    if !self.paused {
                        self.cursor_visible = set;
                    }
                }
                (7, true) => {
                    if !self.paused {
                        self.autowrap = set;
                        if !set {
                            self.wrap_pending = false;
                        }
                    }
                }
                (4, false) => {
                    if !self.paused {
                        self.insert_mode = set;
                    }
                }
                _ => {}
            }
        }
    }

    fn save_cursor(&self) -> SavedCursor {
        SavedCursor {
            x: self.cx,
            y: self.cy,
            wrap_pending: self.wrap_pending,
            charset_dec: self.charset_dec,
        }
    }

    fn restore_cursor(&mut self, s: SavedCursor) {
        self.cx = s.x.min(self.cols - 1);
        self.cy = s.y.min(self.rows - 1);
        self.wrap_pending = s.wrap_pending;
        self.charset_dec = s.charset_dec;
        self.last_printed = None;
    }

    /// Cambio de pantalla alternativa/main. `mode` es 47, 1047 o 1049.
    /// Salir estando pausado reanuda la proyección (ver doc del módulo).
    fn switch_alt(&mut self, on: bool, mode: i64) {
        if on && !self.alt_active {
            if self.paused {
                return;
            }
            if mode == 1049 {
                self.alt_return = self.save_cursor();
            }
            self.alt_active = true;
            self.switches += 1;
            if mode != 47 {
                self.alt_grid = blank_grid(self.cols, self.rows);
            }
            self.touch_all();
            self.invalidate_pending = true;
            self.last_printed = None;
        } else if !on && self.alt_active {
            if self.paused {
                self.paused = false;
                self.pause_reason = None;
            }
            self.alt_active = false;
            self.switches += 1;
            self.touch_all();
            self.invalidate_pending = true;
            self.last_printed = None;
            if mode == 1049 {
                let s = self.alt_return;
                self.restore_cursor(s);
            }
        }
    }

    fn reset_screen(&mut self) {
        // BEG-081: cada RIS es una frontera íntegra nueva.
        self.resyncs += 1;
        self.main_grid = blank_grid(self.cols, self.rows);
        self.alt_grid = blank_grid(self.cols, self.rows);
        self.alt_active = false;
        self.cx = 0;
        self.cy = 0;
        self.wrap_pending = false;
        self.autowrap = true;
        self.insert_mode = false;
        self.cursor_visible = true;
        self.charset_dec = false;
        self.dec_saved = SavedCursor::default();
        self.alt_return = SavedCursor::default();
        self.scroll_top = 0;
        self.scroll_bottom = self.rows - 1;
        self.state = State::Ground;
        self.paused = false;
        self.pause_reason = None;
        self.last_printed = None;
        self.last_char = None;
        self.touch_all();
        self.invalidate_pending = true;
    }

    fn decaln(&mut self) {
        let grid = self.grid_mut();
        for row in grid.iter_mut() {
            for cell in row.iter_mut() {
                *cell = "E".to_string();
            }
        }
        self.cx = 0;
        self.cy = 0;
        self.wrap_pending = false;
        self.touch_all();
    }

    fn line_feed(&mut self) {
        if self.cy == self.scroll_bottom {
            self.scroll_up_between(self.scroll_top, self.scroll_bottom, 1);
        } else if self.cy < self.rows - 1 {
            self.cy += 1;
        }
    }

    fn reverse_index(&mut self) {
        if self.cy == self.scroll_top {
            self.scroll_down_between(self.scroll_top, self.scroll_bottom, 1);
        } else if self.cy > 0 {
            self.cy -= 1;
        }
    }

    fn scroll_up_between(&mut self, top: usize, bottom: usize, n: usize) {
        if top > bottom || bottom >= self.rows {
            return;
        }
        let cols = self.cols;
        let grid = self.grid_mut();
        for _ in 0..n.min(bottom - top + 1) {
            grid.remove(top);
            grid.insert(bottom, vec![" ".to_string(); cols]);
        }
        for y in top..=bottom {
            self.touch(y);
        }
    }

    fn scroll_down_between(&mut self, top: usize, bottom: usize, n: usize) {
        if top > bottom || bottom >= self.rows {
            return;
        }
        let cols = self.cols;
        let grid = self.grid_mut();
        for _ in 0..n.min(bottom - top + 1) {
            grid.remove(bottom);
            grid.insert(top, vec![" ".to_string(); cols]);
        }
        for y in top..=bottom {
            self.touch(y);
        }
    }

    fn put_char(&mut self, c: char) {
        if self.paused {
            return;
        }
        let width = char_width(c);
        if width == 0 {
            // Marca combinante o joiner: se adjunta a la última celda.
            if let Some((x, y)) = self.last_printed {
                if y < self.rows && x < self.cols {
                    let grid = self.grid_mut();
                    grid[y][x].push(c);
                    self.touch(y);
                }
            }
            return;
        }
        if self.wrap_pending {
            self.wrap_pending = false;
            if self.autowrap {
                self.cx = 0;
                self.line_feed();
            }
        }
        if self.cx + width > self.cols {
            if self.autowrap && width <= self.cols {
                self.cx = 0;
                self.line_feed();
            } else {
                return;
            }
        }
        let (cx, cy, cols) = (self.cx, self.cy, self.cols);
        if self.insert_mode {
            let grid = self.grid_mut();
            let row = &mut grid[cy];
            for i in (cx + width..cols).rev() {
                row[i] = row[i - width].clone();
            }
        }
        let grid = self.grid_mut();
        let y = cy;
        grid[y][cx] = c.to_string();
        if width == 2 && cx + 1 < cols {
            grid[y][cx + 1] = String::new();
        }
        self.touch(y);
        self.last_printed = Some((self.cx, y));
        self.last_char = Some(c);
        if self.cx + width >= self.cols {
            self.cx = self.cols - 1;
            if self.autowrap {
                self.wrap_pending = true;
            }
        } else {
            self.cx += width;
        }
    }

    fn erase_cells(&mut self, y: usize, x0: usize, x1: usize) {
        if y >= self.rows {
            return;
        }
        let grid = self.grid_mut();
        for cell in grid[y].iter_mut().skip(x0).take(x1.saturating_sub(x0) + 1) {
            *cell = " ".to_string();
        }
        self.touch(y);
    }

    fn erase_display(&mut self, mode: usize) {
        match mode {
            1 => {
                for y in 0..self.cy {
                    self.erase_cells(y, 0, self.cols - 1);
                }
                self.erase_cells(self.cy, 0, self.cx);
            }
            2 | 3 => {
                for y in 0..self.rows {
                    self.erase_cells(y, 0, self.cols - 1);
                }
            }
            _ => {
                self.erase_cells(self.cy, self.cx, self.cols - 1);
                for y in (self.cy + 1)..self.rows {
                    self.erase_cells(y, 0, self.cols - 1);
                }
            }
        }
        self.last_printed = None;
    }

    fn erase_line(&mut self, mode: usize) {
        match mode {
            1 => self.erase_cells(self.cy, 0, self.cx),
            2 => self.erase_cells(self.cy, 0, self.cols - 1),
            _ => self.erase_cells(self.cy, self.cx, self.cols - 1),
        }
        self.last_printed = None;
    }

    fn erase_chars(&mut self, n: usize) {
        let end = (self.cx + n).min(self.cols) - 1;
        self.erase_cells(self.cy, self.cx, end);
        self.last_printed = None;
    }

    fn insert_lines(&mut self, n: usize) {
        if self.cy >= self.scroll_top && self.cy <= self.scroll_bottom {
            self.scroll_down_between(self.cy, self.scroll_bottom, n);
        }
        self.last_printed = None;
    }

    fn delete_lines(&mut self, n: usize) {
        if self.cy >= self.scroll_top && self.cy <= self.scroll_bottom {
            self.scroll_up_between(self.cy, self.scroll_bottom, n);
        }
        self.last_printed = None;
    }

    fn insert_blanks(&mut self, n: usize) {
        let n = n.min(self.cols - self.cx);
        if n == 0 {
            return;
        }
        let (cx, cy, cols) = (self.cx, self.cy, self.cols);
        let grid = self.grid_mut();
        let row = &mut grid[cy];
        for i in (cx + n..cols).rev() {
            row[i] = row[i - n].clone();
        }
        for cell in row.iter_mut().skip(cx).take(n) {
            *cell = " ".to_string();
        }
        self.touch(cy);
        self.last_printed = None;
    }

    fn delete_chars(&mut self, n: usize) {
        let n = n.min(self.cols - self.cx);
        if n == 0 {
            return;
        }
        let (cx, cy, cols) = (self.cx, self.cy, self.cols);
        let grid = self.grid_mut();
        let row = &mut grid[cy];
        for i in cx..(cols - n) {
            row[i] = row[i + n].clone();
        }
        for cell in row.iter_mut().skip(cols - n) {
            *cell = " ".to_string();
        }
        self.touch(cy);
        self.last_printed = None;
    }
}

impl Screen {
    /// Redimensiona conservando el contenido por la esquina superior
    /// izquierda y el cursor (acotado al nuevo tamaño). Invalida los
    /// diffs: toda base anterior debe pedir instantánea nueva.
    /// Redimensionar al mismo tamaño es un no-op. Devuelve la generación.
    pub fn resize(&mut self, cols: usize, rows: usize) -> u64 {
        let (cols, rows) = (clamp_dim(cols), clamp_dim(rows));
        if cols == self.cols && rows == self.rows {
            return self.gen;
        }
        fn resized(grid: &[Vec<String>], cols: usize, rows: usize) -> Vec<Vec<String>> {
            let mut out = blank_grid(cols, rows);
            for y in 0..rows.min(grid.len()) {
                for x in 0..cols.min(grid[y].len()) {
                    out[y][x] = grid[y][x].clone();
                }
            }
            out
        }
        self.main_grid = resized(&self.main_grid.clone(), cols, rows);
        self.alt_grid = resized(&self.alt_grid.clone(), cols, rows);
        self.row_versions.resize(rows, 0);
        self.dirty = vec![false; rows];
        self.cols = cols;
        self.rows = rows;
        self.cx = self.cx.min(cols - 1);
        self.cy = self.cy.min(rows - 1);
        self.wrap_pending = false;
        self.scroll_top = 0;
        self.scroll_bottom = rows - 1;
        self.last_printed = None;
        self.gen += 1;
        self.invalid_gen = self.gen;
        self.gen
    }

    fn line_text(&self, y: usize) -> String {
        let joined: String = self.grid()[y].iter().map(|c| c.as_str()).collect();
        joined.trim_end().to_string()
    }

    /// Instantánea completa de la pantalla activa.
    pub fn snapshot(&self) -> Snapshot {
        Snapshot {
            gen: self.gen,
            resyncs: self.resyncs,
            switches: self.switches,
            dropped_csi_sequences: self.dropped_csi_sequences,
            cols: self.cols,
            rows: self.rows,
            cursor: self.cursor(),
            alt: self.alt_active,
            paused: self.paused,
            pause_reason: self.pause_reason,
            lines: (0..self.rows).map(|y| self.line_text(y)).collect(),
        }
    }

    /// Filas modificadas desde la generación `since`. Si la base ya
    /// no sirve (`since` 0, anterior a la última invalidación o por
    /// delante de la generación actual) devuelve la instantánea para
    /// que el cliente la aplique y pida la siguiente desde su gen.
    pub fn diff(&self, since: u64) -> Diff {
        if since == 0 || since < self.invalid_gen || since > self.gen {
            return Diff::Snapshot(self.snapshot());
        }
        let changed = (0..self.rows)
            .filter(|&y| self.row_versions[y] > since)
            .map(|y| ChangedRow {
                row: y,
                text: self.line_text(y),
            })
            .collect();
        Diff::Changes {
            gen: self.gen,
            cols: self.cols,
            rows: self.rows,
            cursor: self.cursor(),
            alt: self.alt_active,
            paused: self.paused,
            pause_reason: self.pause_reason,
            changed,
        }
    }
}

/// Escapa una cadena para JSON: comillas, barra, controles C0/C1 y DEL
/// nunca salen crudos (el visor no interpreta secuencias: solo texto).
fn escape_json_into(out: &mut String, text: &str) {
    for c in text.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 || ((0x7F..=0x9F).contains(&(c as u32))) => {
                out.push_str(&format!("\\u{:04x}", c as u32));
            }
            c => out.push(c),
        }
    }
}

pub(crate) fn quoted(text: &str) -> String {
    let mut out = String::with_capacity(text.len() + 2);
    out.push('"');
    escape_json_into(&mut out, text);
    out.push('"');
    out
}

fn cursor_json(cursor: &CursorPos) -> String {
    format!(
        "{{\"x\":{},\"y\":{},\"visible\":{}}}",
        cursor.x, cursor.y, cursor.visible
    )
}

fn pause_json(paused: bool, reason: Option<&'static str>) -> String {
    match (paused, reason) {
        (true, Some(r)) => format!("\"paused\":true,\"pause_reason\":{}", quoted(r)),
        _ => "\"paused\":false,\"pause_reason\":null".to_string(),
    }
}

/// JSON de una instantánea completa (`GET /screen`). Las filas llevan
/// el texto visible (sin blancos finales) ya escapado para JSON.
pub fn render_snapshot_json(snap: &Snapshot) -> String {
    let lines: Vec<String> = snap.lines.iter().map(|l| quoted(l)).collect();
    format!(
        "{{\"gen\":{},\"resyncs\":{},\"dropped_csi_sequences\":{},\"cols\":{},\"rows\":{},\"cursor\":{},\"alt\":{},{},\"lines\":[{}]}}",
        snap.gen,
        snap.resyncs,
        snap.dropped_csi_sequences,
        snap.cols,
        snap.rows,
        cursor_json(&snap.cursor),
        snap.alt,
        pause_json(snap.paused, snap.pause_reason),
        lines.join(",")
    )
}

/// JSON de un diff (`GET /screen?since=N`). Cuando la base no sirve
/// incluye `"snapshot_required":true` y la instantánea completa.
pub fn render_diff_json(diff: &Diff) -> String {
    match diff {
        Diff::Snapshot(snap) => {
            let body = render_snapshot_json(snap);
            let mut out = String::from("{\"snapshot_required\":true,");
            out.push_str(&body[1..]);
            out
        }
        Diff::Changes {
            gen,
            cols,
            rows,
            cursor,
            alt,
            paused,
            pause_reason,
            changed,
        } => {
            let rows_json: Vec<String> = changed
                .iter()
                .map(|r| format!("{{\"row\":{},\"text\":{}}}", r.row, quoted(&r.text)))
                .collect();
            format!(
                "{{\"gen\":{},\"snapshot_required\":false,\"cols\":{},\"rows\":{},\"cursor\":{},\"alt\":{},{},\"changed\":[{}]}}",
                gen,
                cols,
                rows,
                cursor_json(cursor),
                alt,
                pause_json(*paused, *pause_reason),
                rows_json.join(",")
            )
        }
    }
}

/// Anchura de celda de un carácter: 0 marcas combinantes/formatos,
/// 2 rangos anchos (CJK, emoji y afines), 1 el resto. Aproximación
/// acotada a `wcwidth`, suficiente para las secuencias del subconjunto.
pub fn char_width(c: char) -> usize {
    let cp = c as u32;
    if cp == 0 || is_combining(cp) {
        0
    } else if is_wide(cp) {
        2
    } else {
        1
    }
}

fn is_combining(cp: u32) -> bool {
    matches!(cp,
        0x0300..=0x036F | 0x0483..=0x0489 | 0x0591..=0x05BD | 0x05BF
        | 0x05C1..=0x05C2 | 0x05C4..=0x05C7 | 0x0610..=0x061A | 0x064B..=0x065F
        | 0x0670 | 0x06D6..=0x06DC | 0x06DF..=0x06E4 | 0x06E7..=0x06E8
        | 0x06EA..=0x06ED | 0x0711 | 0x0730..=0x074A | 0x07A6..=0x07B0
        | 0x07EB..=0x07F3 | 0x0816..=0x082B | 0x0859..=0x085B | 0x08E3..=0x0902
        | 0x093A | 0x093C | 0x0941..=0x0948 | 0x094D | 0x0951..=0x0957
        | 0x0962..=0x0963 | 0x0981 | 0x09BC | 0x09C1..=0x09C4 | 0x09CD
        | 0x09E2..=0x09E3 | 0x0A01..=0x0A02 | 0x0A3C | 0x0A41..=0x0A42
        | 0x0A47..=0x0A48 | 0x0A4B..=0x0A4D | 0x0A51 | 0x0A70..=0x0A71
        | 0x0A75 | 0x0A81..=0x0A82 | 0x0ABC | 0x0AC1..=0x0AC5 | 0x0AC7..=0x0AC8
        | 0x0ACD | 0x0AE2..=0x0AE3 | 0x0B01 | 0x0BD0 | 0x0BDF | 0x0C3E..=0x0C40
        | 0x0C46..=0x0C48 | 0x0C4A..=0x0C4D | 0x0C55..=0x0C56 | 0x0C62..=0x0C63
        | 0x0C81 | 0x0CBC | 0x0CBF | 0x0CC6 | 0x0CCC..=0x0CCD | 0x0CE2..=0x0CE3
        | 0x0D01 | 0x0D41..=0x0D44 | 0x0D4D | 0x0D62..=0x0D63 | 0x0DCA
        | 0x0DD2..=0x0DD4 | 0x0DD6 | 0x0E31 | 0x0E34..=0x0E3A | 0x0E47..=0x0E4E
        | 0x0EB1 | 0x0EB4..=0x0EB9 | 0x0EBB..=0x0EBC | 0x0EC8..=0x0ECD
        | 0x0F18..=0x0F19 | 0x0F35 | 0x0F37 | 0x0F39 | 0x0F71..=0x0F7E
        | 0x0F80..=0x0F84 | 0x0F86..=0x0F87 | 0x0F8D..=0x0F97 | 0x0F99..=0x0FBC
        | 0x0FC6 | 0x102D..=0x1030 | 0x1032..=0x1037 | 0x1039..=0x103A
        | 0x103D..=0x103E | 0x1058..=0x1059 | 0x105E..=0x1060 | 0x1071..=0x1074
        | 0x1082 | 0x1085..=0x1086 | 0x108D | 0x109D | 0x135D..=0x135F
        | 0x1712..=0x1714 | 0x1732..=0x1734 | 0x1752..=0x1753 | 0x1772..=0x1773
        | 0x17B4..=0x17B5 | 0x17B7..=0x17BD | 0x17C6 | 0x17C9..=0x17D3 | 0x17DD
        | 0x180B..=0x180E | 0x18A9 | 0x1920..=0x1922 | 0x1927..=0x1928 | 0x1932
        | 0x1939..=0x193B | 0x1A17..=0x1A18 | 0x1A1B | 0x1A56 | 0x1A58..=0x1A5E
        | 0x1A60 | 0x1A62 | 0x1A65..=0x1A6C | 0x1A73..=0x1A7C | 0x1A7F
        | 0x1B00..=0x1B03 | 0x1B34 | 0x1B36..=0x1B3A | 0x1B3C | 0x1B42
        | 0x1B6B..=0x1B73 | 0x1B80..=0x1B81 | 0x1BA2..=0x1BA5 | 0x1BA8..=0x1BA9
        | 0x1BAB | 0x1BE6 | 0x1BE8..=0x1BE9 | 0x1BED | 0x1BEF..=0x1BF1
        | 0x1C2C..=0x1C33 | 0x1C36..=0x1C37 | 0x1CD0..=0x1CD2 | 0x1CD4..=0x1CE0
        | 0x1CE2..=0x1CE8 | 0x1CED | 0x1CF4 | 0x1CF8..=0x1CF9 | 0x1DC0..=0x1DF5
        | 0x1DFC..=0x1DFF | 0x200B..=0x200F | 0x202A..=0x202E | 0x2060..=0x2064
        | 0x20D0..=0x20F0 | 0xFE00..=0xFE0F | 0xFE20..=0xFE2F | 0xFEFF
        | 0xFFF9..=0xFFFB | 0x101FD | 0x102E0 | 0x10376..=0x1037A | 0x10A01..=0x10A03
        | 0x10A05..=0x10A06 | 0x10A0C..=0x10A0F | 0x10A38..=0x10A3A | 0x10A3F
        | 0x10AE5..=0x10AE6 | 0x11001 | 0x11038..=0x11046 | 0x1107F..=0x11081
        | 0x110B3..=0x110B6 | 0x110B9..=0x110BA | 0x11100..=0x11102 | 0x11127..=0x1112B
        | 0x1112D..=0x11134 | 0x11173 | 0x11180..=0x11181 | 0x111B6..=0x111BE
        | 0x111CA..=0x111CC | 0x1122F..=0x11231 | 0x11234 | 0x11236..=0x11237
        | 0x112DF | 0x112E3..=0x112EA | 0x11300..=0x11301 | 0x1133C | 0x11340
        | 0x11366..=0x1136C | 0x11370..=0x11374 | 0x11438..=0x1143F | 0x11442..=0x11444
        | 0x11446 | 0x114B3..=0x114B8 | 0x114BA | 0x114BF..=0x114C0 | 0x114C2..=0x114C3
        | 0x115B2..=0x115B5 | 0x115BC..=0x115BD | 0x115BF..=0x115C0 | 0x115DC..=0x115DD
        | 0x11633..=0x1163A | 0x1163D | 0x1163F..=0x11640 | 0x116AB | 0x116AD
        | 0x116B0..=0x116B5 | 0x116B7 | 0x1171D..=0x1171F | 0x11722..=0x11725
        | 0x11727..=0x1172B | 0x11C30..=0x11C36 | 0x11C38..=0x11C3D | 0x11C3F
        | 0x11C92..=0x11CA7 | 0x11CAA..=0x11CB0 | 0x11CB2..=0x11CB3 | 0x11CB5..=0x11CB6
        | 0x16AF0..=0x16AF4 | 0x16B30..=0x16B36 | 0x16F8F..=0x16F92 | 0x1BC9D..=0x1BC9E
        | 0x1D167..=0x1D169 | 0x1D173..=0x1D182 | 0x1D185..=0x1D18B | 0x1D1AA..=0x1D1AD
        | 0x1D242..=0x1D244 | 0x1DA00..=0x1DA36 | 0x1DA3B..=0x1DA6C | 0x1DA75
        | 0x1DA84 | 0x1DA9B..=0x1DA9F | 0x1DAA1..=0x1DAAF | 0x1E000..=0x1E006
        | 0x1E008..=0x1E018 | 0x1E01B..=0x1E021 | 0x1E023..=0x1E024 | 0x1E026..=0x1E02A
        | 0x1E130..=0x1E136 | 0x1E2AE | 0x1E2EC..=0x1E2EF | 0x1E8D0..=0x1E8D6
        | 0x1E944..=0x1E94A | 0xE0100..=0xE01EF | 0x1F3FB..=0x1F3FF
    )
}

fn is_wide(cp: u32) -> bool {
    matches!(cp,
        0x1100..=0x115F | 0x2329..=0x232A | 0x2E80..=0x303E | 0x3041..=0x33FF
        | 0x3400..=0x4DBF | 0x4E00..=0x9FFF | 0xA000..=0xA4CF | 0xAC00..=0xD7A3
        | 0xF900..=0xFAFF | 0xFE10..=0xFE19 | 0xFE30..=0xFE6F | 0xFF00..=0xFF60
        | 0xFFE0..=0xFFE6 | 0x16FE0..=0x16FE4 | 0x17000..=0x187F7 | 0x18800..=0x18CD5
        | 0x1B000..=0x1B152 | 0x1B164..=0x1B167 | 0x1B170..=0x1B2FB | 0x1F004
        | 0x1F0CF | 0x1F18E | 0x1F191..=0x1F19A | 0x1F200..=0x1F202 | 0x1F210..=0x1F23B
        | 0x1F240..=0x1F248 | 0x1F250..=0x1F251 | 0x1F300..=0x1F320 | 0x1F32D..=0x1F335
        | 0x1F337..=0x1F37C | 0x1F37E..=0x1F393 | 0x1F3A0..=0x1F3CA | 0x1F3CF..=0x1F3D3
        | 0x1F3E0..=0x1F3F0 | 0x1F3F4 | 0x1F3F8..=0x1F43E | 0x1F440 | 0x1F442..=0x1F4FC
        | 0x1F4FF..=0x1F53D | 0x1F54B..=0x1F54E | 0x1F550..=0x1F567 | 0x1F57A
        | 0x1F595..=0x1F596 | 0x1F5A4 | 0x1F5FB..=0x1F64F | 0x1F680..=0x1F6C5
        | 0x1F6CC | 0x1F6D0..=0x1F6D2 | 0x1F6D5..=0x1F6D7 | 0x1F6DC..=0x1F6DF
        | 0x1F6EB..=0x1F6EC | 0x1F6F4..=0x1F6FC | 0x1F7E0..=0x1F7EB | 0x1F7F0
        | 0x1F90C..=0x1F93A | 0x1F93C..=0x1F945 | 0x1F947..=0x1F9FF | 0x1FA70..=0x1FA74
        | 0x1FA78..=0x1FA7C | 0x1FA80..=0x1FA86 | 0x1FA90..=0x1FAAC | 0x1FAB0..=0x1FABA
        | 0x1FAC0..=0x1FAC5 | 0x1FAD0..=0x1FAD9 | 0x1FAE0..=0x1FAE7 | 0x1FAF0..=0x1FAF6
        | 0x20000..=0x2FFFD | 0x30000..=0x3FFFD
    )
}

/// Mapa DEC especial (charset `ESC ( 0`): dibujo de cajas habitual.
fn dec_special(c: char) -> char {
    match c {
        '_' => ' ',
        '`' => '◆',
        'a' => '▒',
        'b' => '␉',
        'j' => '┘',
        'k' => '┐',
        'l' => '┌',
        'm' => '└',
        'n' => '┼',
        'o' => '⎺',
        'p' => '⎻',
        'q' => '─',
        'r' => '⎼',
        's' => '⎽',
        't' => '├',
        'u' => '┤',
        'v' => '┴',
        'w' => '┬',
        'x' => '│',
        'y' => '≤',
        'z' => '≥',
        '{' => 'π',
        '|' => '≠',
        '}' => '£',
        '~' => '·',
        _ => c,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lines(s: &Screen) -> Vec<String> {
        s.snapshot().lines
    }

    #[test]
    fn texto_y_cursor() {
        let mut s = Screen::new(20, 5);
        s.feed_str("hola\r\nmundo");
        assert_eq!(lines(&s)[0], "hola");
        assert_eq!(lines(&s)[1], "mundo");
        assert_eq!(
            s.cursor(),
            CursorPos {
                x: 5,
                y: 1,
                visible: true
            }
        );
    }

    #[test]
    fn unicode_ancho_y_combinantes() {
        let mut s = Screen::new(10, 3);
        // e + aguda combinante ocupa una celda; el emoji, dos.
        s.feed_str("cafe\u{301} \u{1F30D}X");
        assert_eq!(lines(&s)[0], "cafe\u{301} \u{1F30D}X");
        assert_eq!(s.cursor().x, 8);
        let mut s = Screen::new(10, 3);
        s.feed_str("\u{4F60}\u{597D}!");
        assert_eq!(lines(&s)[0], "\u{4F60}\u{597D}!");
        assert_eq!(s.cursor().x, 5);
    }

    #[test]
    fn barra_de_progreso_sobreescribe() {
        let mut s = Screen::new(20, 3);
        s.feed_str("10%\r50%\r100%\r\nfin");
        assert_eq!(lines(&s)[0], "100%");
        assert_eq!(lines(&s)[1], "fin");
    }

    #[test]
    fn cursor_y_borrados_csi() {
        let mut s = Screen::new(20, 3);
        s.feed_str("abcdef\u{1B}[3D\u{1B}[K");
        assert_eq!(lines(&s)[0], "abc");
        let mut s = Screen::new(20, 3);
        s.feed_str("aaa\r\nbbb\u{1B}[1;1H\u{1B}[J");
        assert!(lines(&s).iter().all(|l| l.is_empty()), "{:?}", lines(&s));
    }

    #[test]
    fn autowrap_en_la_ultima_columna() {
        let mut s = Screen::new(5, 3);
        s.feed_str("abcdefgh");
        assert_eq!(lines(&s)[0], "abcde");
        assert_eq!(lines(&s)[1], "fgh");
    }

    #[test]
    fn scroll_al_borde_inferior() {
        let mut s = Screen::new(10, 3);
        s.feed_str("a\r\nb\r\nc\r\nd");
        assert_eq!(lines(&s)[0], "b");
        assert_eq!(lines(&s)[1], "c");
        assert_eq!(lines(&s)[2], "d");
    }

    #[test]
    fn alt_screen_restaura_la_principal_y_el_cursor() {
        let mut s = Screen::new(20, 4);
        s.feed_str("MAIN");
        s.feed_str("\u{1B}[?1049h\u{1B}[HALT!");
        let snap = s.snapshot();
        assert!(snap.alt);
        assert_eq!(snap.lines[0], "ALT!");
        s.feed_str("\u{1B}[?1049l");
        let snap = s.snapshot();
        assert!(!snap.alt);
        assert_eq!(snap.lines[0], "MAIN");
        assert_eq!(snap.cursor.x, 4, "1049 restaura el cursor guardado");
    }

    #[test]
    fn diff_solo_filas_modificadas() {
        let mut s = Screen::new(20, 4);
        s.feed_str("uno\r\ndos\r\n");
        let g1 = s.gen();
        s.feed_str("\u{1B}[2;1Htres");
        match s.diff(g1) {
            Diff::Changes { changed, .. } => {
                assert_eq!(changed.len(), 1, "{changed:?}");
                assert_eq!(changed[0].row, 1);
                assert_eq!(changed[0].text, "tres");
            }
            other => panic!("esperaba Changes, fue {other:?}"),
        }
        match s.diff(s.gen()) {
            Diff::Changes { changed, .. } => assert!(changed.is_empty()),
            other => panic!("esperaba Changes vacío, fue {other:?}"),
        }
        assert!(matches!(s.diff(0), Diff::Snapshot(_)));
        assert!(matches!(s.diff(s.gen() + 99), Diff::Snapshot(_)));
    }

    #[test]
    fn diff_invalida_tras_resize_y_cambio_de_pantalla() {
        let mut s = Screen::new(20, 4);
        s.feed_str("x");
        let g = s.gen();
        s.resize(10, 4);
        assert!(matches!(s.diff(g), Diff::Snapshot(_)), "resize invalida");
        s.feed_str("y");
        let g2 = s.gen();
        s.feed_str("\u{1B}[?1049h");
        assert!(matches!(s.diff(g2), Diff::Snapshot(_)), "alt invalida");
    }

    #[test]
    fn switches_cuenta_solo_cambios_efectivos() {
        // BEG-087: entrar y salir de la alternativa cuenta una vez
        // cada cambio efectivo; repetir entrar estando ya dentro
        // es un no-op sin nuevo cambio de época.
        let mut s = Screen::new(20, 4);
        assert_eq!(s.snapshot().switches, 0);
        s.feed_str("\u{1B}[?1049h");
        assert_eq!(s.snapshot().switches, 1);
        s.feed_str("\u{1B}[?1049h");
        assert_eq!(s.snapshot().switches, 1, "ya en la alternativa: no-op");
        s.feed_str("\u{1B}[?1049l");
        assert_eq!(s.snapshot().switches, 2);
        s.feed_str("\u{1B}[?1049l");
        assert_eq!(s.snapshot().switches, 2, "ya en la principal: no-op");
    }

    #[test]
    fn resize_preserva_contenido_y_cursor_acotado() {
        let mut s = Screen::new(10, 5);
        s.feed_str("HolaMundo\u{1B}[4;8HQ");
        assert_eq!(s.cursor().x, 8);
        s.resize(5, 2);
        let snap = s.snapshot();
        assert_eq!(snap.cols, 5);
        assert_eq!(snap.rows, 2);
        assert_eq!(snap.lines[0], "HolaM");
        assert_eq!(
            snap.cursor,
            CursorPos {
                x: 4,
                y: 1,
                visible: true
            }
        );
        let g = s.gen();
        s.resize(5, 2);
        assert_eq!(s.gen(), g, "mismo tamaño = no-op");
    }

    #[test]
    fn pausa_dcs_congela_y_ris_reanuda() {
        let mut s = Screen::new(30, 3);
        s.feed_str("AB");
        s.feed_str("\u{1B}Ppayload-secreto\u{1B}\\CD");
        let snap = s.snapshot();
        assert!(snap.paused);
        assert_eq!(snap.pause_reason, Some("dcs"));
        assert_eq!(snap.lines[0], "AB", "congelada: CD no se aplico");
        let json = render_snapshot_json(&snap);
        assert!(!json.contains("payload-secreto"), "{json}");
        assert!(!json.contains("CD\""), "{json}");
        s.feed_str("\u{1B}cfresh");
        let snap = s.snapshot();
        assert!(!snap.paused);
        assert_eq!(snap.lines[0], "fresh");
    }

    #[test]
    fn pausa_apc_y_salida_de_alt_reanuda() {
        let mut s = Screen::new(30, 3);
        s.feed_str("\u{1B}[?1049hENALT");
        s.feed_str("\u{1B}_Gfg\u{1B}\\MAS");
        let snap = s.snapshot();
        assert!(snap.paused);
        assert_eq!(snap.pause_reason, Some("apc"));
        assert_eq!(snap.lines[0], "ENALT");
        s.feed_str("\u{1B}[?1049lVOLVIO");
        let snap = s.snapshot();
        assert!(!snap.paused);
        assert!(!snap.alt);
        assert_eq!(snap.lines[0], "VOLVIO");
    }

    #[test]
    fn csi_enorme_se_descarta_entera_y_se_cuenta() {
        // BEG-109: una CSI con miles de bytes de parámetros no
        // crece el búfer: al pasar MAX_CSI_BYTES se descarta la
        // secuencia completa (nada se aplica) y el texto siguiente
        // entra con normalidad.
        let mut s = Screen::new(30, 3);
        let mut evil = String::from("\u{1b}[");
        evil.push_str(&"9".repeat(5000));
        evil.push('m');
        evil.push_str("ok");
        s.feed_str(&evil);
        let snap = s.snapshot();
        assert_eq!(snap.lines[0], "ok", "el exceso no se aplicó ni tragó lo siguiente");
        assert_eq!(snap.dropped_csi_sequences, 1);
        assert!(
            render_snapshot_json(&snap).contains("\"dropped_csi_sequences\":1"),
            "el contador se declara en el JSON de la instantánea"
        );
        // Una CSI normal sigue funcionando y no cuenta.
        s.feed_str("\u{1b}[31mRED\u{1b}[0m");
        assert_eq!(lines(&s)[0], "okRED");
        assert_eq!(s.snapshot().dropped_csi_sequences, 1);
        // ESC aborta también el descarte.
        let mut evil2 = String::from("\u{1b}[");
        evil2.push_str(&"9".repeat(500));
        evil2.push_str("\u{1b}[2Kfin");
        s.feed_str(&evil2);
        assert_eq!(s.snapshot().dropped_csi_sequences, 2);
    }

    #[test]
    fn osc52_no_entra_en_la_vista() {
        let mut s = Screen::new(30, 3);
        s.feed_str("\u{1B}]52;c;U0VDU0VT\u{7}visible");
        let snap = s.snapshot();
        assert_eq!(snap.lines[0], "visible");
        assert!(!snap.paused, "OSC acotada no pausa");
        let json = render_snapshot_json(&snap);
        assert!(!json.contains("U0VDU0VT"), "{json}");
    }

    #[test]
    fn json_nunca_lleva_secuencias_crudas() {
        let mut s = Screen::new(30, 3);
        s.feed_str("a\u{1B}[31mRED\u{1B}[0m");
        let snap = s.snapshot();
        assert_eq!(snap.lines[0], "aRED", "SGR se consume, texto queda");
        let json = render_snapshot_json(&snap);
        assert!(!json.contains('\u{1B}'), "sin ESC crudo: {json}");
        assert!(json.contains("aRED"), "{json}");
        // Una comilla y una barra en el texto salen escapadas.
        let mut s = Screen::new(30, 3);
        s.feed_str("di\"jo\\");
        let json = render_snapshot_json(&s.snapshot());
        assert!(json.contains("di\\\"jo\\\\"), "{json}");
    }

    #[test]
    fn charset_dec_y_guardar_cursor() {
        let mut s = Screen::new(30, 3);
        s.feed_str("\u{1B}(0lqk\u{1B}(Babc");
        assert_eq!(lines(&s)[0], "\u{250C}\u{2500}\u{2510}abc");
        let mut s = Screen::new(30, 3);
        s.feed_str("ab\u{1B}7\u{1B}[3;3H\u{1B}8");
        assert_eq!(
            s.cursor(),
            CursorPos {
                x: 2,
                y: 0,
                visible: true
            }
        );
    }

    #[test]
    fn insertar_lineas_y_cursor_oculto() {
        let mut s = Screen::new(10, 5);
        s.feed_str("1\r\n2\r\n3\u{1B}[2;1H\u{1B}[L");
        assert_eq!(lines(&s)[0], "1");
        assert_eq!(lines(&s)[1], "");
        assert_eq!(lines(&s)[2], "2");
        assert_eq!(lines(&s)[3], "3");
        s.feed_str("\u{1B}[?25l");
        assert!(!s.cursor().visible);
    }

    #[test]
    fn ris_cuenta_como_frontera_de_resincronizacion() {
        // BEG-081: el RIS acredita la frontera íntegra en la vista;
        // un BEL intermedio no mueve ni la rejilla ni el contador.
        let mut s = Screen::new(20, 3);
        s.feed_str("antes");
        assert_eq!(s.resync_count(), 0);
        assert_eq!(s.snapshot().resyncs, 0);
        s.feed_str("\u{7}\u{7}");
        assert_eq!(s.resync_count(), 0, "BEL no resincroniza");
        assert_eq!(lines(&s)[0], "antes");
        s.feed_str("\u{1B}cnuevo");
        assert_eq!(s.resync_count(), 1);
        let snap = s.snapshot();
        assert_eq!(snap.resyncs, 1);
        assert_eq!(snap.lines[0], "nuevo", "el RIS borra lo anterior");
        let json = render_snapshot_json(&snap);
        assert!(json.contains("\"resyncs\":1"), "{json}");
    }

    #[test]
    fn utf8_partido_entre_trozos() {
        let mut s = Screen::new(10, 2);
        let bytes = "\u{1F30D}!".as_bytes();
        s.feed_bytes(&bytes[..2]);
        s.feed_bytes(&bytes[2..]);
        assert_eq!(lines(&s)[0], "\u{1F30D}!");
        assert_eq!(s.cursor().x, 3);
    }
}
