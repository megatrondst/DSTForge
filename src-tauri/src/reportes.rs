//! DSTForge v2.0.0 — Bloque 3C: reporte de diagnóstico exportable
//! (`GET /api/sistema/reporte?formato=html|json|zip&privacidad=1&nota=...`).
//!
//! Réplica en Rust de `core/reporte.py` (AAL v1.5.0/v1.6.0): agrega en un
//! único documento el estado completo del equipo para soporte o archivo —
//! resumen del sistema, eventos críticos, salud de discos S.M.A.R.T./NVMe,
//! drivers y firmware, red/puertos e IP pública. Tres salidas:
//!
//!   * `generar_datos_reporte()`: dict JSON-serializable con todos los datos;
//!   * `renderizar_reporte_html()`: documento HTML5 autocontenido (CSS oscuro
//!     embebido, 100% offline, sin CDNs ni <script>) listo para guardar o
//!     imprimir;
//!   * `generar_zip_reporte()`: .zip en memoria con el HTML y el JSON.
//!
//! Diseño a prueba de fallos: cada fuente se invoca aislada — si una falla,
//! su sección registra un dict/error limpio y el resto del reporte se genera
//! igualmente. Ningún fallo parcial aborta el reporte.
//!
//! IMP-02: el reporte es 100 % offline por defecto. La IP pública
//! (`api.ipify.org`) SOLO se consulta con el parámetro explícito
//! `incluir_ip_publica=1|true|si`; sin él la sección queda
//! `{ok: false, ip: null, omitido_offline: true}`.
//!
//! Modo privacidad (`privacidad=1|true|si`):
//!   * NO se consulta la IP pública (se marca `oculto_privacidad`);
//!   * el nombre de usuario y el del equipo se sustituyen por «<USUARIO>» y
//!     «<EQUIPO>», tanto en `meta` como en cualquier cadena del reporte
//!     (rutas `C:\Users\<usuario>` incluidas);
//!   * las IPv4 privadas/locales (10.x, 172.16-31.x, 192.168.x, 169.254.x) se
//!     enmascaran conservando los dos primeros octetos (192.168.1.45 ->
//!     192.168.x.x). `127.0.0.1` y `0.0.0.0` se conservan intactas.
//!
//! Seguridad del HTML: TODO texto dinámico pasa por `esc()` (equivalente a
//! `html.escape(quote=True)`): un mensaje de evento o un nombre de proceso con
//! `<script>` se muestra como texto, nunca se ejecuta.
//!
//! Las fuentes reales (diagnostico/nvme_smart/actualizaciones/red/config) se
//! resuelven de forma perezosa: con `Fuentes` inyectado (callables para
//! pruebas) no se toca ningún módulo del sistema.

use crate::api_common;
use serde_json::{json, Value};
use std::io::Write;
use std::sync::OnceLock;

// ---------------------------------------------------------------------------
// Modo privacidad: patrones de saneado
// ---------------------------------------------------------------------------

/// Rutas de perfil de Windows: «C:\Users\<usuario>...», «C:\Users/<usuario>...»
/// o «C:\Documents and Settings\<usuario>...». Se sustituye el segmento
/// COMPLETO «C:\Users\<usuario>» (unidad + carpeta + nombre de usuario) por
/// «<USUARIO>», conservando los subdirectorios restantes de la ruta.
fn re_ruta_perfil() -> &'static regex::Regex {
    static RE: OnceLock<regex::Regex> = OnceLock::new();
    RE.get_or_init(|| {
        regex::Regex::new(
            r#"(?i)\b[a-z]:[\\/](?:users|documents and settings)[\\/][^\\/\s"'<>|;]+"#,
        )
        .expect("regex de ruta de perfil válida")
    })
}

/// IPv4 punteada (se valida octeto a octeto antes de enmascarar).
fn re_ipv4() -> &'static regex::Regex {
    static RE: OnceLock<regex::Regex> = OnceLock::new();
    RE.get_or_init(|| {
        regex::Regex::new(r"\b(\d{1,3})\.(\d{1,3})\.(\d{1,3})\.(\d{1,3})\b")
            .expect("regex de IPv4 válida")
    })
}

/// True si la IPv4 «o1.o2.x.x» pertenece a un rango privado/local:
/// 10.0.0.0/8, 172.16.0.0/12, 192.168.0.0/16 o link-local 169.254.0.0/16.
fn es_ipv4_privada(o1: u32, o2: u32) -> bool {
    o1 == 10
        || (o1 == 172 && (16..=31).contains(&o2))
        || (o1 == 192 && o2 == 168)
        || (o1 == 169 && o2 == 254)
}

/// Enmascara las IPv4 privadas/locales de `texto` conservando los dos primeros
/// octetos: «192.168.1.45» -> «192.168.x.x». Las IPv4 públicas, las
/// malformadas (octetos > 255) y las conservadas (127.0.0.1, 0.0.0.0) se
/// dejan intactas.
fn sanear_ipv4(texto: &str) -> String {
    re_ipv4()
        .replace_all(texto, |caps: &regex::Captures| {
            let completo = caps.get(0).map(|m| m.as_str()).unwrap_or("");
            // Loopback y «todas las interfaces» no revelan la red local.
            if completo == "127.0.0.1" || completo == "0.0.0.0" {
                return completo.to_string();
            }
            let mut octetos = [0u32; 4];
            for (i, slot) in octetos.iter_mut().enumerate() {
                *slot = caps
                    .get(i + 1)
                    .and_then(|m| m.as_str().parse::<u32>().ok())
                    .unwrap_or(u32::MAX);
            }
            if octetos.iter().any(|&o| o > 255) {
                return completo.to_string(); // no es una IPv4 válida: no se toca
            }
            if !es_ipv4_privada(octetos[0], octetos[1]) {
                return completo.to_string(); // IPv4 pública: no revela la red local
            }
            format!("{}.{}.x.x", octetos[0], octetos[1])
        })
        .into_owned()
}

/// Sanea una cadena para el modo privacidad (en este orden):
///   1. rutas de perfil «C:\Users\<usuario>» -> «<USUARIO>» (se conserva el
///      resto de la ruta, p. ej. «<USUARIO>\AppData\Local\Temp\...»);
///   2. apariciones sueltas del nombre de usuario real -> «<USUARIO>»;
///   3. apariciones sueltas del nombre de equipo real -> «<EQUIPO>»;
///   4. IPv4 privadas/locales -> «a.b.x.x» (127.0.0.1 y 0.0.0.0 intactas).
///
/// Los nombres reales solo se sustituyen si son suficientemente largos para no
/// enmascarar texto ajeno por casualidad (mínimo 3 caracteres).
fn sanear_texto(texto: &str, usuario: &str, equipo: &str) -> String {
    let mut salida = re_ruta_perfil()
        .replace_all(texto, "<USUARIO>")
        .into_owned();
    if usuario.chars().count() >= 3 {
        let re = regex::Regex::new(&format!(r"(?i)\b{}\b", regex::escape(usuario)))
            .expect("regex de usuario válida");
        salida = re.replace_all(&salida, "<USUARIO>").into_owned();
    }
    if equipo.chars().count() >= 3 {
        let re = regex::Regex::new(&format!(r"(?i)\b{}\b", regex::escape(equipo)))
            .expect("regex de equipo válida");
        salida = re.replace_all(&salida, "<EQUIPO>").into_owned();
    }
    sanear_ipv4(&salida)
}

/// Aplica `sanear_texto` a TODAS las cadenas del reporte (recursivo por dicts
/// y listas; las claves de objeto NO se sustituyen, igual que el original). El
/// resto de tipos (números, null, bool) se conservan.
fn sanear_valor(valor: &Value, usuario: &str, equipo: &str) -> Value {
    match valor {
        Value::String(s) => Value::String(sanear_texto(s, usuario, equipo)),
        Value::Array(lista) => Value::Array(
            lista
                .iter()
                .map(|v| sanear_valor(v, usuario, equipo))
                .collect(),
        ),
        Value::Object(obj) => Value::Object(
            obj.iter()
                .map(|(k, v)| (k.clone(), sanear_valor(v, usuario, equipo)))
                .collect(),
        ),
        otro => otro.clone(),
    }
}

// ---------------------------------------------------------------------------
// Resolución de fuentes (inyectables para pruebas; reales por defecto)
// ---------------------------------------------------------------------------

/// Dict de callables con las fuentes del reporte. Cada una devuelve el dato
/// crudo o `Err(mensaje)` (el llamador lo traduce a un dict/error limpio).
pub struct Fuentes {
    pub resumen: Box<dyn Fn() -> Result<Value, String> + Send + Sync>,
    pub eventos: Box<dyn Fn() -> Result<Value, String> + Send + Sync>,
    pub discos: Box<dyn Fn() -> Result<Value, String> + Send + Sync>,
    pub drivers: Box<dyn Fn() -> Result<Value, String> + Send + Sync>,
    pub info_red: Box<dyn Fn() -> Result<Value, String> + Send + Sync>,
    pub puertos: Box<dyn Fn() -> Result<Value, String> + Send + Sync>,
    pub ip_publica: Box<dyn Fn() -> Result<Value, String> + Send + Sync>,
    pub admin: bool,
}

impl Fuentes {
    /// Fuentes reales: diagnostico (resumen/eventos), nvme_smart (discos),
    /// actualizaciones (drivers), red (info/puertos/IP pública) y config
    /// (administrador).
    pub fn reales() -> Self {
        Self {
            resumen: Box::new(|| Ok(crate::diagnostico::obtener_resumen_sistema())),
            eventos: Box::new(|| {
                Ok(Value::Array(crate::diagnostico::obtener_eventos_criticos(
                    15,
                )))
            }),
            discos: Box::new(|| Ok(crate::nvme_smart::salud_discos())),
            drivers: Box::new(|| Ok(super::actualizaciones::inventario_drivers())),
            info_red: Box::new(|| Ok(crate::red::info_red())),
            puertos: Box::new(|| Ok(crate::red::datos_puertos())),
            ip_publica: Box::new(|| Ok(crate::red::obtener_ip_publica())),
            admin: crate::config::es_admin(),
        }
    }
}

/// Invoca la fuente `clave` de forma aislada; ante fallo devuelve un
/// dict/error limpio con los valores saneados por defecto (nunca lanza).
fn datos_o_error(fuentes: &Fuentes, clave: &str, saneado: Value) -> Value {
    let res = match clave {
        "resumen" => (fuentes.resumen)(),
        "eventos" => (fuentes.eventos)(),
        "discos" => (fuentes.discos)(),
        "drivers" => (fuentes.drivers)(),
        "info_red" => (fuentes.info_red)(),
        "puertos" => (fuentes.puertos)(),
        "ip_publica" => (fuentes.ip_publica)(),
        _ => Err(format!("fuente no disponible: {clave}")),
    };
    match res {
        Ok(v) => v,
        Err(e) => {
            let mensaje = {
                let corto: String = e.chars().take(300).collect();
                if corto.trim().is_empty() {
                    "error de fuente"
                } else {
                    &corto
                }
                .to_string()
            };
            let mut objeto = saneado;
            if let Some(map) = objeto.as_object_mut() {
                map.insert("ok".to_string(), json!(false));
                map.insert("error".to_string(), json!(mensaje));
            }
            objeto
        }
    }
}

/// Nombre de usuario real (`USERNAME` -> `USER`), igual que el original.
fn usuario_real() -> String {
    std::env::var("USERNAME")
        .ok()
        .filter(|s| !s.is_empty())
        .or_else(|| std::env::var("USER").ok())
        .unwrap_or_default()
}

/// Nombre de equipo real (`COMPUTERNAME` con respaldo FFI getcomputername),
/// equivalente a `socket.gethostname()`.
fn equipo_real() -> String {
    if let Ok(nombre) = std::env::var("COMPUTERNAME") {
        if !nombre.is_empty() {
            return nombre;
        }
    }
    #[cfg(target_os = "windows")]
    {
        let mut buffer = [0u16; 512];
        let codigo = unsafe {
            #[link(name = "kernel32")]
            extern "system" {
                fn GetComputerNameW(buffer: *mut u16, size: *mut u32) -> i32;
            }
            let mut size: u32 = buffer.len() as u32;
            GetComputerNameW(buffer.as_mut_ptr(), &mut size)
        };
        if codigo != 0 {
            let largo = buffer.iter().position(|&c| c == 0).unwrap_or(buffer.len());
            return String::from_utf16_lossy(&buffer[..largo]);
        }
    }
    String::new()
}

// ---------------------------------------------------------------------------
// Generación del dict de datos del reporte
// ---------------------------------------------------------------------------

/// Reúne el diagnóstico completo del equipo en un dict JSON-serializable con
/// las fuentes inyectadas (estructura documentada en la cabecera del módulo;
/// equivale a `generar_datos_reporte(privacidad, fuentes, nota)`).
///
/// IMP-02: la consulta de IP pública es OPT-IN. Con
/// `incluir_ip_publica = false` (valor por defecto de la generación) NO se
/// invoca la fuente `ip_publica` (ni `api.ipify.org` en las fuentes reales)
/// y la sección queda `{ok: false, ip: null, omitido_offline: true}`: el
/// reporte es 100 % offline salvo petición explícita del usuario.
pub fn generar_datos_reporte_con(
    fuentes: &Fuentes,
    privacidad: bool,
    incluir_ip_publica: bool,
    nota: &str,
) -> Value {
    // Nota opcional del usuario: se trunca a 400 caracteres. El escape XSS se
    // aplica al renderizar y, con privacidad, el saneado de identidad/IP se
    // aplica más abajo a todas las cadenas del dict (incluida la nota).
    let nota: String = nota.chars().take(400).collect();

    // -- meta ---------------------------------------------------------------
    let equipo = equipo_real();
    let usuario = usuario_real();
    let admin = fuentes.admin;

    let meta = json!({
        "app": "DSTForge",
        "version": crate::config::APP_VERSION,
        "fecha": api_common::marca_local(),
        "privacidad": privacidad,
        "admin": admin,
        "equipo": equipo,
        "usuario": usuario,
        "nota": nota,
    });

    // -- secciones de diagnóstico (cada una aislada) -------------------------
    let sistema = datos_o_error(fuentes, "resumen", json!({}));
    let eventos = datos_o_error(fuentes, "eventos", json!({ "eventos": [] }));
    let discos = datos_o_error(fuentes, "discos", json!({ "discos": [] }));
    let drivers = datos_o_error(
        fuentes,
        "drivers",
        json!({ "componentes": {}, "resumen": { "total": 0, "antiguos": 0 } }),
    );
    let info_red = datos_o_error(fuentes, "info_red", json!({}));
    let puertos = datos_o_error(fuentes, "puertos", json!({ "conexiones": [] }));

    // IP pública: en modo privacidad NO se consulta (no se llama al servicio).
    // IMP-02: fuera de privacidad también queda omitida salvo opt-in explícito
    // (`incluir_ip_publica = true`); por defecto el reporte no sale a internet.
    let ip_publica = if privacidad {
        json!({ "ok": false, "ip": null, "oculto_privacidad": true })
    } else if incluir_ip_publica {
        datos_o_error(fuentes, "ip_publica", json!({ "ip": null }))
    } else {
        json!({ "ok": false, "ip": null, "omitido_offline": true })
    };

    // Normalización defensiva de las respuestas crudas (las fuentes reales ya
    // cumplen su contrato; los dobles de prueba pueden no hacerlo).
    let sistema = if sistema.is_object() {
        sistema
    } else {
        json!({ "error": "Respuesta no reconocida del resumen del sistema" })
    };
    let eventos = match eventos {
        Value::Object(obj) if !obj.contains_key("eventos") => json!({
            "ok": false,
            "eventos": [],
            "error": obj.get("error").and_then(Value::as_str).unwrap_or("Respuesta no reconocida"),
        }),
        otro => otro,
    };
    let discos = match discos {
        Value::Array(lista) => json!({ "ok": true, "discos": lista }),
        Value::Object(_) => discos,
        _ => json!({ "ok": false, "discos": [], "error": "Respuesta no reconocida" }),
    };
    let drivers = if drivers.is_object() {
        drivers
    } else {
        json!({
            "ok": false,
            "componentes": {},
            "resumen": { "total": 0, "antiguos": 0 },
            "error": "Respuesta no reconocida del inventario",
        })
    };
    let info_red = if info_red.is_object() {
        info_red
    } else {
        json!({ "error": "Respuesta no reconocida de la configuración de red" })
    };
    let puertos = match puertos {
        Value::Array(lista) => json!({ "ok": true, "conexiones": lista }),
        Value::Object(_) => puertos,
        _ => json!({
            "ok": false, "conexiones": [],
            "error": "Respuesta no reconocida de los puertos TCP",
        }),
    };
    let ip_publica = if ip_publica.is_object() {
        ip_publica
    } else {
        json!({ "ok": false, "ip": null, "error": "Respuesta no reconocida de la IP pública" })
    };

    let mut datos = json!({
        "meta": meta,
        "sistema": sistema,
        "eventos_criticos": eventos,
        "discos_smart": discos,
        "drivers": drivers,
        "red": { "info": info_red, "puertos": puertos, "ip_publica": ip_publica },
    });

    // -- modo privacidad: identidad y red fuera, cadenas saneadas -----------
    if privacidad {
        if let Some(obj) = datos.get_mut("meta").and_then(Value::as_object_mut) {
            obj.insert("usuario".to_string(), json!("<USUARIO>"));
            obj.insert("equipo".to_string(), json!("<EQUIPO>"));
        }
        // El saneado usa los nombres reales y recorre TODAS las cadenas.
        datos = sanear_valor(&datos, &usuario, &equipo);
    }
    datos
}

/// Versión con las fuentes reales (la usa el handler HTTP).
pub fn generar_datos_reporte(privacidad: bool, incluir_ip_publica: bool, nota: &str) -> Value {
    let fuentes = Fuentes::reales();
    generar_datos_reporte_con(&fuentes, privacidad, incluir_ip_publica, nota)
}

// ---------------------------------------------------------------------------
// Renderizado HTML (autocontenido, oscuro, 100% offline)
// ---------------------------------------------------------------------------

/// CSS oscuro embebido: ninguna petición externa (sin CDNs ni fuentes).
const CSS: &str = ":root{color-scheme:dark}\n\
*{box-sizing:border-box}\n\
body{margin:0;background:#0d1117;color:#e6edf3;\n\
     font-family:\"Segoe UI\",system-ui,-apple-system,sans-serif;font-size:14px;\n\
     line-height:1.5}\n\
.wrap{max-width:1080px;margin:0 auto;padding:24px 20px 48px}\n\
header.cab{border:1px solid #30363d;border-radius:10px;padding:18px 20px;\n\
           background:#161b22;margin-bottom:22px}\n\
header.cab h1{margin:0 0 6px;font-size:22px;color:#58a6ff}\n\
header.cab .sub{color:#8b949e;font-size:13px}\n\
.badge{display:inline-block;padding:2px 10px;border-radius:999px;font-size:12px;\n\
       font-weight:600;margin-left:8px;vertical-align:middle}\n\
.badge.priv{background:#1f6feb33;color:#79c0ff;border:1px solid #1f6feb}\n\
.badge.admin{background:#23863633;color:#56d364;border:1px solid #238636}\n\
.badge.noadmin{background:#6e768133;color:#8b949e;border:1px solid #6e7681}\n\
section{border:1px solid #30363d;border-radius:10px;background:#161b22;\n\
        margin-bottom:18px;overflow:hidden}\n\
section>h2{margin:0;padding:12px 18px;font-size:16px;background:#1c2128;\n\
           border-bottom:1px solid #30363d;color:#e6edf3}\n\
section .cuerpo{padding:14px 18px}\n\
section .cuerpo h3{margin:16px 0 8px;font-size:14px;color:#58a6ff}\n\
section .cuerpo h3:first-child{margin-top:0}\n\
table{border-collapse:collapse;width:100%;font-size:13px}\n\
th,td{border:1px solid #30363d;padding:6px 10px;text-align:left;\n\
      vertical-align:top}\n\
th{background:#1c2128;color:#8b949e;font-weight:600;white-space:nowrap}\n\
td.num{text-align:right;font-variant-numeric:tabular-nums;white-space:nowrap}\n\
.kv{display:grid;grid-template-columns:repeat(auto-fit,minmax(220px,1fr));\n\
    gap:10px}\n\
.kv .campo{border:1px solid #30363d;border-radius:8px;padding:8px 12px;\n\
           background:#0d1117}\n\
.kv .campo .etq{color:#8b949e;font-size:12px;text-transform:uppercase;\n\
                letter-spacing:.4px}\n\
.kv .campo .val{font-size:15px;font-weight:600;word-break:break-word}\n\
.aviso{border:1px solid #9e6a03;border-radius:8px;background:#9e6a031a;\n\
       color:#e3b341;padding:8px 12px;margin:6px 0;font-size:13px}\n\
.ok{color:#56d364}.mal{color:#f85149}.neu{color:#8b949e}\n\
code.ruta{background:#0d1117;border:1px solid #30363d;border-radius:6px;\n\
          padding:1px 6px;font-size:12px;word-break:break-all}\n\
footer.pie{color:#6e7681;font-size:12px;text-align:center;margin-top:26px}\n\
.nota-reporte{border:1px solid #1f6feb;border-left:4px solid #58a6ff;\n\
  border-radius:8px;background:#1f6feb14;padding:10px 14px;margin-top:14px;\n\
  font-size:13px;color:#e6edf3;word-break:break-word}\n\
.nota-reporte .nota-etq{color:#79c0ff;font-size:11px;text-transform:uppercase;\n\
  letter-spacing:.4px;margin-bottom:4px}\n";

/// Etiqueta legible de una métrica numérica ausente.
const GUION: &str = "—";

/// Escape XSS de cualquier valor dinámico: SIEMPRE html.escape(str(...),
/// quote=True), incluso para números y None.
fn esc(valor: &Value) -> String {
    let texto = match valor {
        Value::Null => String::new(),
        Value::String(s) => s.clone(),
        Value::Bool(b) => b.to_string(),
        Value::Number(n) => n.to_string(),
        other => other.to_string(),
    };
    let mut salida = String::with_capacity(texto.len());
    for c in texto.chars() {
        match c {
            '&' => salida.push_str("&amp;"),
            '<' => salida.push_str("&lt;"),
            '>' => salida.push_str("&gt;"),
            '"' => salida.push_str("&quot;"),
            '\'' => salida.push_str("&#x27;"),
            otro => salida.push(otro),
        }
    }
    salida
}

/// Valor como string para celdas de tabla (None -> «»).
fn esc_valor(valor: Option<&Value>) -> String {
    match valor {
        None => String::new(),
        Some(v) => esc(v),
    }
}

/// Número legible (convención española: 1.234,5) o «—» si no es numérico.
fn fmt_num(valor: Option<&Value>, sufijo: &str) -> String {
    let Some(valor) = valor else {
        return GUION.to_string();
    };
    let Some(n) = valor.as_f64() else {
        return GUION.to_string();
    };
    let (entero_txt, decimales) = if valor.is_f64() {
        (format!("{:.1}", n), true)
    } else {
        (format!("{}", n as i64), false)
    };
    let (signo, digesto) = match entero_txt.strip_prefix('-') {
        Some(resto) => ("-", resto),
        None => ("", entero_txt.as_str()),
    };
    let mut salida = String::new();
    if decimales {
        let (entera, dec) = digesto.split_once('.').unwrap_or((digesto, ""));
        salida.push_str(signo);
        salida.push_str(&fmt_miles(entera));
        if !dec.is_empty() {
            salida.push(',');
            salida.push_str(dec);
        }
    } else {
        salida.push_str(signo);
        salida.push_str(&fmt_miles(digesto));
    }
    salida.push_str(sufijo);
    salida
}

/// Separador de miles español (punto) para una cadena de dígitos.
fn fmt_miles(digitos: &str) -> String {
    if digitos.is_empty() || !digitos.chars().all(|c| c.is_ascii_digit()) {
        return digitos.to_string();
    }
    let numero: String = digitos
        .chars()
        .filter(|&c| c != '0' || digitos != "0")
        .collect();
    let numero = if numero.is_empty() { "0" } else { &numero };
    let mut salida = String::new();
    let chars: Vec<char> = numero.chars().collect();
    for (i, &c) in chars.iter().enumerate() {
        if i > 0 && (chars.len() - i).is_multiple_of(3) {
            salida.push('.');
        }
        salida.push(c);
    }
    salida
}

/// Bytes a unidad legible (B/KiB/MiB/GiB/TiB/PiB) o «—».
fn fmt_bytes(valor: Option<&Value>) -> String {
    let Some(valor) = valor else {
        return GUION.to_string();
    };
    let Some(mut n) = valor.as_f64() else {
        return GUION.to_string();
    };
    for unidad in ["B", "KiB", "MiB", "GiB", "TiB", "PiB"] {
        if n < 1024.0 || unidad == "PiB" {
            let es_entero = n.fract() == 0.0 && n.abs() < 1e15;
            if es_entero {
                return format!("{:.0} {unidad}", n);
            }
            return format!("{:.1} {unidad}", n);
        }
        n /= 1024.0;
    }
    GUION.to_string()
}

/// Tabla HTML sencilla: columnas = (etiqueta, clave); filas = lista de dicts.
/// Todas las celdas pasan por `esc()`; una clave ausente se muestra como «».
fn tabla(columnas: &[(&str, &str)], filas: &[Value]) -> String {
    if filas.is_empty() {
        return "<p class=\"neu\">Sin datos.</p>".to_string();
    }
    let mut salidas = String::from("<table><thead><tr>");
    for (etiqueta, _) in columnas {
        salidas.push_str("<th>");
        salidas.push_str(&esc(&json!(etiqueta)));
        salidas.push_str("</th>");
    }
    salidas.push_str("</tr></thead><tbody>");
    for fila in filas {
        salidas.push_str("<tr>");
        for (_, clave) in columnas {
            salidas.push_str("<td>");
            salidas.push_str(&esc_valor(fila.get(clave)));
            salidas.push_str("</td>");
        }
        salidas.push_str("</tr>");
    }
    salidas.push_str("</tbody></table>");
    salidas
}

/// Campo .kv (etiqueta/valor) de una sección.
fn campo_kv(etq: &str, valor: &str) -> String {
    format!(
        "<div class=\"campo\"><div class=\"etq\">{}</div><div class=\"val\">{}</div></div>",
        esc(&json!(etq)),
        esc(&json!(valor))
    )
}

/// Texto o «—» de un campo opcional del dict.
fn texto_o_guion(obj: &Value, clave: &str) -> String {
    obj.get(clave)
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .unwrap_or_else(|| GUION.to_string())
}

/// Cabecera: app, versión, fecha, modoprivacidad, admin, equipo y usuario.
fn seccion_meta(datos: &Value) -> String {
    let meta = datos.get("meta").cloned().unwrap_or_else(|| json!({}));
    let privilegio = if meta.get("admin").and_then(Value::as_bool).unwrap_or(false) {
        "<span class=\"badge admin\">Administrador</span>"
    } else {
        "<span class=\"badge noadmin\">Sin elevación</span>"
    };
    let modo = if meta
        .get("privacidad")
        .and_then(Value::as_bool)
        .unwrap_or(false)
    {
        "<span class=\"badge priv\">MODO PRIVACIDAD</span>"
    } else {
        ""
    };
    let filas = [
        ("Aplicación", meta.get("app").cloned()),
        ("Versión", meta.get("version").cloned()),
        ("Fecha del reporte", meta.get("fecha").cloned()),
        ("Equipo", meta.get("equipo").cloned()),
        ("Usuario", meta.get("usuario").cloned()),
        (
            "Privilegios",
            Some(json!(
                if meta.get("admin").and_then(Value::as_bool).unwrap_or(false) {
                    "Administrador"
                } else {
                    "Usuario estándar"
                }
            )),
        ),
    ];
    // IMP-09: `campo_kv` ya escapa su valor, así que aquí se pasa el texto
    // SIN pre-escapar; con `esc_valor` el valor se escapaba dos veces y en
    // Modo Privacidad se veía «&lt;USUARIO&gt;» literal en el reporte.
    let campos: String = filas
        .iter()
        .map(|(etq, valor)| campo_kv(etq, &str_o_vacio(valor.as_ref())))
        .collect();
    // Nota opcional del usuario: destacada en la cabecera. El valor pasa por
    // esc() (html.escape quote=True): XSS imposible aunque la nota contenga
    // <script> o comillas.
    let nota = meta
        .get("nota")
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim()
        .to_string();
    let bloque_nota = if nota.is_empty() {
        String::new()
    } else {
        format!(
            "<div class=\"nota-reporte\"><div class=\"nota-etq\">Nota del usuario \
             (problema descrito)</div><div>{}</div></div>",
            esc(&json!(nota))
        )
    };
    let version = meta.get("version").and_then(Value::as_str).unwrap_or("");
    let fecha = meta.get("fecha").and_then(Value::as_str).unwrap_or("");
    format!(
        "<header class=\"cab\"><h1>Reporte de diagnóstico DSTForge {}{}</h1>\
         <div class=\"sub\">Documento generado por DSTForge {} — {}</div>{}\
         <div class=\"kv\" style=\"margin-top:14px\">{}</div>{}</header>",
        esc(&json!(version)),
        modo,
        esc(&json!(version)),
        esc(&json!(fecha)),
        privilegio,
        campos,
        bloque_nota,
    )
}

/// String visible de un campo opcional (None/null -> ""; números a texto),
/// equivalente a `str(valor or "")` de Python.
fn str_o_vacio(valor: Option<&Value>) -> String {
    match valor {
        None | Some(Value::Null) => String::new(),
        Some(Value::String(s)) => s.clone(),
        Some(Value::Number(n)) => n.to_string(),
        Some(Value::Bool(b)) => b.to_string(),
        Some(otro) => otro.to_string(),
    }
}

/// ¿Hay alerta de `critical_warning`? (IMP-09) El valor que emite
/// `nvme_smart.rs` es el byte SMART de la página 0 (un ENTERO): la alerta
/// salta si es distinto de 0. Se tolera un bool para lecturas ya
/// normalizadas; ausente o no numérico => sin alerta.
fn critical_warning_alerta(valor: Option<&Value>) -> bool {
    match valor {
        Some(Value::Bool(b)) => *b,
        Some(v) => v.as_u64().map(|n| n != 0).unwrap_or(false),
        None => false,
    }
}

/// Resumen de sistema: RAM, uptime, edición/build de Windows, pagefile.
fn seccion_sistema(datos: &Value) -> String {
    let s = datos.get("sistema").cloned().unwrap_or(Value::Null);
    let s = if s.is_object() { s } else { json!({}) };
    let tiene_datos = s.get("ram_total").map(|v| !v.is_null()).unwrap_or(false)
        || s.get("so_edicion").map(|v| !v.is_null()).unwrap_or(false);
    if s.get("error").and_then(Value::as_str).is_some() && !tiene_datos {
        return format!(
            "<section><h2>Resumen de Sistema</h2><div class=\"cuerpo\">\
             <div class=\"aviso\">No se pudo leer el resumen del sistema: {}</div></div></section>",
            esc(s.get("error").unwrap_or(&Value::Null))
        );
    }
    let pct_txt = match s.get("ram_pct") {
        Some(v) if !v.is_null() => format!("{}%", esc_valor(Some(v))),
        _ => GUION.to_string(),
    };
    let version_build = {
        let part1 = str_o_vacio(s.get("so_version"));
        let part2 = str_o_vacio(s.get("so_build"));
        let partes: Vec<&str> = [part1.as_str(), part2.as_str()]
            .into_iter()
            .filter(|p| !p.is_empty())
            .collect();
        if partes.is_empty() {
            GUION.to_string()
        } else {
            partes.join(" / ")
        }
    };
    let filas = [
        ("RAM total", fmt_bytes(s.get("ram_total"))),
        (
            "RAM en uso",
            format!("{} ({})", fmt_bytes(s.get("ram_usada")), pct_txt),
        ),
        ("RAM libre", fmt_bytes(s.get("ram_libre"))),
        ("Tiempo encendido", texto_o_guion(&s, "uptime")),
        ("Sistema operativo", texto_o_guion(&s, "so_edicion")),
        ("Versión / build", version_build),
        ("Pagefile", fmt_bytes(s.get("pagefile_bytes"))),
    ];
    let campos: String = filas
        .iter()
        .map(|(etq, valor)| campo_kv(etq, valor))
        .collect();
    format!(
        "<section><h2>Resumen de Sistema</h2><div class=\"cuerpo\">\
         <div class=\"kv\">{}</div></div></section>",
        campos
    )
}

/// Salud de discos S.M.A.R.T./NVMe: temperatura, vida útil, TBW, TBR, letras
/// y alertas por disco.
fn seccion_discos(datos: &Value) -> String {
    let seccion = datos.get("discos_smart").cloned().unwrap_or(Value::Null);
    let seccion = if seccion.is_object() {
        seccion
    } else {
        json!({})
    };
    let discos: Vec<Value> = seccion
        .get("discos")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    if seccion.get("error").and_then(Value::as_str).is_some() && discos.is_empty() {
        return format!(
            "<section><h2>Salud de Discos S.M.A.R.T. / NVMe</h2>\
             <div class=\"cuerpo\"><div class=\"aviso\">No se pudo leer la \
             salud de los discos: {}</div></div></section>",
            esc(seccion.get("error").unwrap_or(&Value::Null))
        );
    }
    if discos.is_empty() {
        return "<section><h2>Salud de Discos S.M.A.R.T. / NVMe</h2>\
                <div class=\"cuerpo\"><p class=\"neu\">No se detectaron discos \
                físicos (o la consulta requiere administrador).</p></div>\
                </section>"
            .to_string();
    }
    let mut filas: Vec<Value> = Vec::new();
    for d in &discos {
        let Some(d) = d.as_object() else { continue };
        let d = Value::Object(d.clone());
        let letras = match d.get("letras") {
            Some(Value::Array(lista)) => lista
                .iter()
                .map(|v| str_o_vacio(Some(v)))
                .collect::<Vec<_>>()
                .join(", "),
            Some(otro) => {
                let t = str_o_vacio(Some(otro));
                if t.is_empty() {
                    GUION.to_string()
                } else {
                    t
                }
            }
            None => GUION.to_string(),
        };
        let mut alertas: Vec<String> = Vec::new();
        // IMP-09: nvme_smart emite `critical_warning` como entero (u8 de la
        // página SMART), no como bool: con `as_bool()` la alerta nunca saltaba.
        if critical_warning_alerta(d.get("critical_warning")) {
            alertas.push("critical_warning".to_string());
        }
        if let Some(err) = d.get("errores_medios").and_then(Value::as_i64) {
            if err != 0 {
                alertas.push(format!("{err} errores de medios"));
            }
        }
        let temp = d
            .get("temperatura_c")
            .and_then(Value::as_f64)
            .unwrap_or(0.0);
        if temp >= 70.0 {
            alertas.push("temperatura alta".to_string());
        }
        let salud = d.get("salud").and_then(Value::as_str).unwrap_or("");
        if !salud.is_empty() && !matches!(salud.to_lowercase().as_str(), "healthy" | "ok" | "buena")
        {
            alertas.push(format!("salud: {salud}"));
        }
        filas.push(json!({
            "modelo": texto_o_guion(&d, "modelo"),
            "tipo": texto_o_guion(&d, "tipo"),
            "gb": fmt_num(d.get("gb"), " GB"),
            "salud": texto_o_guion(&d, "salud"),
            "temperatura": fmt_num(d.get("temperatura_c"), " °C"),
            "vida_util": fmt_num(d.get("vida_util_pct"), " %"),
            "tbw": fmt_num(d.get("tbw_tb"), " TB"),
            "tbr": fmt_num(d.get("tbr_tb"), " TB"),
            "horas": fmt_num(d.get("horas_encendido"), " h"),
            "letras": letras,
            "alertas": if alertas.is_empty() { "ninguna".to_string() } else { alertas.join("; ") },
        }));
    }
    let t = tabla(
        &[
            ("Modelo", "modelo"),
            ("Tipo", "tipo"),
            ("Tamaño", "gb"),
            ("Salud", "salud"),
            ("Temperatura", "temperatura"),
            ("Vida útil", "vida_util"),
            ("TBW", "tbw"),
            ("TBR", "tbr"),
            ("Horas", "horas"),
            ("Letras", "letras"),
            ("Alertas", "alertas"),
        ],
        &filas,
    );
    format!(
        "<section><h2>Salud de Discos S.M.A.R.T. / NVMe</h2>\
         <div class=\"cuerpo\">{}</div></section>",
        t
    )
}

/// Drivers y firmware: GPU, placa+BIOS, red, audio y almacenamiento.
fn seccion_drivers(datos: &Value) -> String {
    let inv = datos.get("drivers").cloned().unwrap_or(Value::Null);
    let inv = if inv.is_object() { inv } else { json!({}) };
    let componentes = inv.get("componentes").cloned().unwrap_or_else(|| json!({}));
    let componentes = if componentes.is_object() {
        componentes
    } else {
        json!({})
    };
    let hay_componentes = componentes
        .as_object()
        .map(|obj| {
            obj.values().any(|v| match v {
                Value::Null => false,
                Value::Array(a) => !a.is_empty(),
                Value::Object(o) => !o.is_empty(),
                Value::String(s) => !s.is_empty(),
                Value::Number(n) => n.as_f64() != Some(0.0),
                Value::Bool(b) => *b,
            })
        })
        .unwrap_or(false);
    if inv.get("error").and_then(Value::as_str).is_some() && !hay_componentes {
        return format!(
            "<section><h2>Drivers y Firmware</h2><div class=\"cuerpo\">\
             <div class=\"aviso\">No se pudo consultar el inventario de \
             drivers: {}</div></div></section>",
            esc(inv.get("error").unwrap_or(&Value::Null))
        );
    }

    let mut bloques: Vec<String> = Vec::new();
    // GPU
    let mut filas: Vec<Value> = Vec::new();
    if let Some(lista) = componentes.get("gpu").and_then(Value::as_array) {
        for g in lista {
            let Some(g) = g.as_object() else { continue };
            let g = Value::Object(g.clone());
            let antiguedad = texto_o_guion(&g, "antiguedad_txt");
            let antiguedad = if antiguedad == GUION {
                texto_o_guion(&g, "antiguedad")
            } else {
                antiguedad
            };
            filas.push(json!({
                "nombre": texto_o_guion(&g, "nombre"),
                "fabricante": texto_o_guion(&g, "fabricante"),
                "driver": texto_o_guion(&g, "driver_version"),
                "comercial": texto_o_guion(&g, "version_comercial"),
                "fecha": texto_o_guion(&g, "fecha"),
                "antiguedad": antiguedad,
                "enlace": texto_o_guion(&g, "enlace"),
            }));
        }
    }
    if !filas.is_empty() {
        bloques.push(format!(
            "<h3>GPU</h3>{}",
            tabla(
                &[
                    ("Nombre", "nombre"),
                    ("Fabricante", "fabricante"),
                    ("Driver", "driver"),
                    ("Versión comercial", "comercial"),
                    ("Fecha", "fecha"),
                    ("Antigüedad", "antiguedad"),
                    ("Enlace oficial", "enlace"),
                ],
                &filas,
            )
        ));
    }
    // Placa base + BIOS
    let pb = componentes
        .get("placa_bios")
        .cloned()
        .unwrap_or(Value::Null);
    if pb.is_object() && !pb.as_object().map(|o| o.is_empty()).unwrap_or(true) {
        let campos: String = [
            ("Fabricante", texto_o_guion(&pb, "fabricante")),
            ("Modelo", texto_o_guion(&pb, "modelo")),
            ("Versión de placa", texto_o_guion(&pb, "version_placa")),
            ("BIOS", texto_o_guion(&pb, "bios_version")),
            ("Fecha de BIOS", texto_o_guion(&pb, "bios_fecha")),
            ("Enlace oficial", texto_o_guion(&pb, "enlace")),
        ]
        .iter()
        .map(|(etq, valor)| campo_kv(etq, valor))
        .collect();
        bloques.push(format!(
            "<h3>Placa base y BIOS</h3><div class=\"kv\">{}</div>",
            campos
        ));
    }
    // Red / audio / almacenamiento
    for (titulo, clave) in [("Adaptadores de red", "red"), ("Audio", "audio")] {
        let mut filas: Vec<Value> = Vec::new();
        if let Some(lista) = componentes.get(clave).and_then(Value::as_array) {
            for d in lista {
                let Some(d) = d.as_object() else { continue };
                let d = Value::Object(d.clone());
                let antiguedad = texto_o_guion(&d, "antiguedad_txt");
                let antiguedad = if antiguedad == GUION {
                    texto_o_guion(&d, "antiguedad")
                } else {
                    antiguedad
                };
                filas.push(json!({
                    "nombre": texto_o_guion(&d, "nombre"),
                    "fabricante": texto_o_guion(&d, "fabricante"),
                    "driver": texto_o_guion(&d, "driver_version"),
                    "fecha": texto_o_guion(&d, "fecha"),
                    "antiguedad": antiguedad,
                    "enlace": texto_o_guion(&d, "enlace"),
                }));
            }
        }
        if !filas.is_empty() {
            bloques.push(format!(
                "<h3>{}</h3>{}",
                esc(&json!(titulo)),
                tabla(
                    &[
                        ("Nombre", "nombre"),
                        ("Fabricante", "fabricante"),
                        ("Driver", "driver"),
                        ("Fecha", "fecha"),
                        ("Antigüedad", "antiguedad"),
                        ("Enlace oficial", "enlace"),
                    ],
                    &filas,
                )
            ));
        }
    }
    let mut filas: Vec<Value> = Vec::new();
    if let Some(lista) = componentes.get("almacenamiento").and_then(Value::as_array) {
        for d in lista {
            let Some(d) = d.as_object() else { continue };
            let d = Value::Object(d.clone());
            filas.push(json!({
                "modelo": texto_o_guion(&d, "modelo"),
                "firmware": texto_o_guion(&d, "firmware"),
                "interfaz": texto_o_guion(&d, "interfaz"),
                "media": texto_o_guion(&d, "media"),
                "enlace": texto_o_guion(&d, "enlace"),
            }));
        }
    }
    if !filas.is_empty() {
        bloques.push(format!(
            "<h3>Almacenamiento (firmware)</h3>{}",
            tabla(
                &[
                    ("Modelo", "modelo"),
                    ("Firmware", "firmware"),
                    ("Interfaz", "interfaz"),
                    ("Medio", "media"),
                    ("Enlace oficial", "enlace"),
                ],
                &filas,
            )
        ));
    }
    if bloques.is_empty() {
        bloques.push("<p class=\"neu\">Sin componentes de hardware detectados.</p>".to_string());
    }
    let resumen = inv.get("resumen").cloned().unwrap_or_else(|| json!({}));
    let resumen = if resumen.is_object() {
        resumen
    } else {
        json!({})
    };
    let nota = format!(
        "<p class=\"neu\">{} componente(s) inventariado(s), {} con driver \
         antiguo.</p>",
        esc(resumen.get("total").unwrap_or(&json!(0))),
        esc(resumen.get("antiguos").unwrap_or(&json!(0)))
    );
    format!(
        "<section><h2>Drivers y Firmware</h2><div class=\"cuerpo\">{}{}</div></section>",
        nota,
        bloques.join("")
    )
}

/// Eventos críticos (BSOD/TDR/Kernel-Power): lista o aviso de error.
fn seccion_eventos(datos: &Value) -> String {
    let seccion = datos
        .get("eventos_criticos")
        .cloned()
        .unwrap_or(Value::Null);
    let mut eventos: Vec<Value> = Vec::new();
    let mut error: Option<String> = None;
    match &seccion {
        Value::Array(lista) => eventos = lista.clone(),
        Value::Object(obj) => {
            if let Some(lista) = obj.get("eventos").and_then(Value::as_array) {
                eventos = lista.clone();
            }
            error = obj.get("error").and_then(Value::as_str).map(str::to_string);
        }
        _ => {}
    }
    if error.is_some() && eventos.is_empty() {
        return format!(
            "<section><h2>Eventos Críticos</h2><div class=\"cuerpo\">\
             <div class=\"aviso\">No se pudieron leer los eventos del \
             registro: {}</div></div></section>",
            esc(&json!(error.unwrap_or_default()))
        );
    }
    if eventos.is_empty() {
        return "<section><h2>Eventos Críticos</h2><div class=\"cuerpo\">\
                <p class=\"ok\">Sin eventos críticos registrados \
                (BSOD/TDR/Kernel-Power).</p></div></section>"
            .to_string();
    }
    let mut filas: Vec<Value> = Vec::new();
    for ev in &eventos {
        let Some(ev) = ev.as_object() else { continue };
        let ev = Value::Object(ev.clone());
        let fecha = texto_o_guion(&ev, "fecha_iso");
        let fecha = if fecha == GUION {
            texto_o_guion(&ev, "fecha")
        } else {
            fecha
        };
        let proveedor = texto_o_guion(&ev, "proveedor");
        let proveedor = if proveedor == GUION {
            texto_o_guion(&ev, "provider")
        } else {
            proveedor
        };
        let mensaje = texto_o_guion(&ev, "mensaje");
        let mensaje = if mensaje == GUION {
            texto_o_guion(&ev, "message")
        } else {
            mensaje
        };
        filas.push(json!({
            "fecha": fecha,
            "categoria": texto_o_guion(&ev, "categoria"),
            "severidad": texto_o_guion(&ev, "severidad"),
            "proveedor": proveedor,
            "id": ev.get("id").cloned().unwrap_or(Value::Null),
            "mensaje": mensaje,
        }));
    }
    let t = tabla(
        &[
            ("Fecha", "fecha"),
            ("Categoría", "categoria"),
            ("Severidad", "severidad"),
            ("Proveedor", "proveedor"),
            ("ID", "id"),
            ("Mensaje", "mensaje"),
        ],
        &filas,
    );
    format!(
        "<section><h2>Eventos Críticos</h2><div class=\"cuerpo\">{}</div></section>",
        t
    )
}

/// Red: adaptador activo, IP pública (u ocultación por privacidad), puertos
/// TCP por proceso.
fn seccion_red(datos: &Value) -> String {
    let red = datos.get("red").cloned().unwrap_or(Value::Null);
    let red = if red.is_object() { red } else { json!({}) };
    let info = red.get("info").cloned().unwrap_or_else(|| json!({}));
    let info = if info.is_object() { info } else { json!({}) };
    let puertos = red.get("puertos").cloned().unwrap_or_else(|| json!({}));
    let puertos = if puertos.is_object() {
        puertos
    } else {
        json!({})
    };
    let ip_pub = red.get("ip_publica").cloned().unwrap_or_else(|| json!({}));
    let ip_pub = if ip_pub.is_object() {
        ip_pub
    } else {
        json!({})
    };

    let mut bloques: Vec<String> = Vec::new();
    // Adaptador activo
    if !info.as_object().map(|o| o.is_empty()).unwrap_or(true) {
        let adaptador = texto_o_guion(&info, "adaptador");
        let adaptador = if adaptador == GUION {
            texto_o_guion(&info, "nombre")
        } else {
            adaptador
        };
        let ipv4 = texto_o_guion(&info, "ipv4");
        let ipv4 = if ipv4 == GUION {
            texto_o_guion(&info, "ip")
        } else {
            ipv4
        };
        let dns = info
            .get("dns")
            .and_then(Value::as_array)
            .map(|lista| {
                lista
                    .iter()
                    .map(|v| str_o_vacio(Some(v)))
                    .collect::<Vec<_>>()
                    .join(", ")
            })
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| GUION.to_string());
        let filas = [
            ("Adaptador", adaptador),
            ("Estado", texto_o_guion(&info, "estado")),
            ("IPv4", ipv4),
            ("Máscara", texto_o_guion(&info, "mascara")),
            ("Gateway", texto_o_guion(&info, "gateway")),
            ("DNS", dns),
            ("Origen del DNS", texto_o_guion(&info, "dns_origen")),
        ];
        let campos: String = filas
            .iter()
            .map(|(etq, valor)| campo_kv(etq, valor))
            .collect();
        let aviso = match info.get("error").and_then(Value::as_str) {
            Some(err) => format!(
                "<div class=\"aviso\">No se pudo leer la configuración de red: \
                 {}</div>",
                esc(&json!(err))
            ),
            None => String::new(),
        };
        bloques.push(format!(
            "<h3>Adaptador de red</h3>{}<div class=\"kv\">{}</div>",
            aviso, campos
        ));
    } else {
        bloques.push(
            "<h3>Adaptador de red</h3><p class=\"neu\">Sin datos del \
             adaptador.</p>"
                .to_string(),
        );
    }
    // IP pública
    if ip_pub
        .get("oculto_privacidad")
        .and_then(Value::as_bool)
        .unwrap_or(false)
    {
        bloques.push(
            "<h3>IP pública</h3><p class=\"neu\">Ocultada en modo privacidad.</p>".to_string(),
        );
    } else if ip_pub
        .get("omitido_offline")
        .and_then(Value::as_bool)
        .unwrap_or(false)
    {
        // IMP-02: omitida por defecto (reporte 100 % offline, sin opt-in).
        bloques.push(
            "<h3>IP pública</h3><p class=\"neu\">Omitida (offline por \
             defecto; activa «Incluir IP pública» para consultarla).</p>"
                .to_string(),
        );
    } else if ip_pub.get("ok").and_then(Value::as_bool).unwrap_or(false) {
        bloques.push(format!(
            "<h3>IP pública</h3><p><code class=\"ruta\">{}</code></p>",
            esc(ip_pub.get("ip").unwrap_or(&Value::Null))
        ));
    } else {
        let error = ip_pub
            .get("error")
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty())
            .unwrap_or("sin datos");
        bloques.push(format!(
            "<h3>IP pública</h3><p class=\"neu\">No disponible: {}</p>",
            esc(&json!(error))
        ));
    }
    // Puertos TCP
    let conexiones: Vec<Value> = puertos
        .get("conexiones")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    if puertos.get("error").and_then(Value::as_str).is_some() && conexiones.is_empty() {
        bloques.push(format!(
            "<h3>Puertos TCP</h3><div class=\"aviso\">No se pudieron consultar \
             las conexiones: {}</div>",
            esc(puertos.get("error").unwrap_or(&Value::Null))
        ));
    } else if conexiones.is_empty() {
        bloques.push(
            "<h3>Puertos TCP</h3><p class=\"neu\">Sin conexiones TCP \
             registradas.</p>"
                .to_string(),
        );
    } else {
        let mut filas: Vec<Value> = Vec::new();
        for c in &conexiones {
            let Some(c) = c.as_object() else { continue };
            let c = Value::Object(c.clone());
            filas.push(json!({
                "puerto": c.get("puerto_local").cloned().unwrap_or(Value::Null),
                "direccion_local": texto_o_guion(&c, "direccion_local"),
                "direccion_remota": texto_o_guion(&c, "direccion_remota"),
                "puerto_remoto": c.get("puerto_remoto").cloned().unwrap_or(Value::Null),
                "estado": texto_o_guion(&c, "estado"),
                "pid": c.get("pid").cloned().unwrap_or(Value::Null),
                "proceso": texto_o_guion(&c, "proceso"),
            }));
        }
        bloques.push(format!(
            "<h3>Puertos TCP ({})</h3>{}",
            filas.len(),
            tabla(
                &[
                    ("Puerto", "puerto"),
                    ("Dirección local", "direccion_local"),
                    ("Dirección remota", "direccion_remota"),
                    ("Puerto remoto", "puerto_remoto"),
                    ("Estado", "estado"),
                    ("PID", "pid"),
                    ("Proceso", "proceso"),
                ],
                &filas,
            )
        ));
    }
    format!(
        "<section><h2>Red y Puertos</h2><div class=\"cuerpo\">{}</div></section>",
        bloques.join("")
    )
}

/// Documento HTML5 completo y autocontenido del reporte (100% offline: CSS
/// oscuro embebido, sin CDNs, sin <script> externos). TODO texto dinámico se
/// escapa con `esc()` (html.escape quote=True): cualquier contenido hostil se
/// muestra como texto plano y nunca se ejecuta (XSS imposible).
pub fn renderizar_reporte_html(datos: &Value) -> String {
    let datos = if datos.is_object() {
        datos.clone()
    } else {
        json!({})
    };
    let secciones = [
        seccion_meta(&datos),
        seccion_sistema(&datos),
        seccion_discos(&datos),
        seccion_drivers(&datos),
        seccion_eventos(&datos),
        seccion_red(&datos),
    ]
    .join("");
    let meta = datos.get("meta").cloned().unwrap_or_else(|| json!({}));
    let version = meta.get("version").and_then(Value::as_str).unwrap_or("");
    let titulo = format!("Reporte de diagnóstico DSTForge {version}");
    format!(
        "<!DOCTYPE html>\n<html lang=\"es\">\n<head>\n<meta charset=\"utf-8\">\n\
         <meta name=\"viewport\" content=\"width=device-width, initial-scale=1\">\n\
         <title>{}</title>\n<style>{}</style>\n</head>\n<body>\n<div class=\"wrap\">\n{}\n\
         <footer class=\"pie\">Generado por DSTForge {} — reporte de diagnóstico \
         local (sin envío a ningún servidor).</footer>\n</div>\n</body>\n</html>\n",
        esc(&json!(titulo)),
        CSS,
        secciones,
        esc(&json!(version)),
    )
}

// ---------------------------------------------------------------------------
// Exportación ZIP (HTML + JSON en memoria) y handler HTTP
// ---------------------------------------------------------------------------

/// Timestamp de nombre de archivo `%Y%m%d_%H%M%S` a partir de la marca local
/// (`2026-12-16 14:03:05` -> `20261216_140305`): el espacio pasa a `_` y se
/// filtran `-` y `:` (equivalente a `time.strftime("%Y%m%d_%H%M%S")`).
fn marca_archivo() -> String {
    api_common::marca_local()
        .replace(' ', "_")
        .replace(['-', ':'], "")
}

/// Genera el .zip del reporte en memoria (deflate, igual que
/// `zipfile.ZipFile(buffer, "w", ZIP_DEFLATED)` de reporte.py) y devuelve
/// `(bytes_zip, nombre_archivo)`. Contiene exactamente dos entradas:
///   * `reporte_dstforge.html`: el reporte renderizado (autocontenido);
///   * `reporte_dstforge.json`: los datos crudos en UTF-8 con indentación 2.
pub fn generar_zip_reporte_con(
    fuentes: &Fuentes,
    privacidad: bool,
    incluir_ip_publica: bool,
    nota: &str,
) -> Result<(Vec<u8>, String), String> {
    let datos = generar_datos_reporte_con(fuentes, privacidad, incluir_ip_publica, nota);
    let html_reporte = renderizar_reporte_html(&datos);
    let json_reporte = serde_json::to_string_pretty(&datos)
        .map_err(|e| format!("no se pudo serializar el JSON del reporte: {e}"))?;

    let mut buffer: Vec<u8> = Vec::new();
    {
        let mut escritor = zip::ZipWriter::new(std::io::Cursor::new(&mut buffer));
        let opciones = zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Deflated);
        escritor
            .start_file("reporte_dstforge.html", opciones)
            .map_err(|e| format!("no se pudo crear la entrada HTML del zip: {e}"))?;
        escritor
            .write_all(html_reporte.as_bytes())
            .map_err(|e| format!("no se pudo escribir el HTML del zip: {e}"))?;
        escritor
            .start_file("reporte_dstforge.json", opciones)
            .map_err(|e| format!("no se pudo crear la entrada JSON del zip: {e}"))?;
        escritor
            .write_all(json_reporte.as_bytes())
            .map_err(|e| format!("no se pudo escribir el JSON del zip: {e}"))?;
        escritor
            .finish()
            .map_err(|e| format!("no se pudo cerrar el zip del reporte: {e}"))?;
    }
    Ok((
        buffer,
        format!("dstforge_diagnostico_{}.zip", marca_archivo()),
    ))
}

/// Versión con las fuentes reales (la usa el handler HTTP para formato=zip).
pub fn generar_zip_reporte(
    privacidad: bool,
    incluir_ip_publica: bool,
    nota: &str,
) -> Result<(Vec<u8>, String), String> {
    let fuentes = Fuentes::reales();
    generar_zip_reporte_con(&fuentes, privacidad, incluir_ip_publica, nota)
}

/// `GET /api/sistema/reporte?formato=html|json|zip&privacidad=1&nota=...`
///
/// Réplica exacta del endpoint de limpieza.py (~línea 832): lectura pura (no
/// modifica nada) y cada fuente aislada (un fallo parcial no aborta el
/// reporte). `formato` ∈ html|json|zip, cualquier otro valor -> 400 con JSON
/// `{"error": "Formato no válido: ..."}`. El cuerpo se sirve como adjunto
/// (`Content-Disposition: attachment; filename="dstforge_diagnostico_<ts>.<ext>"`).
pub async fn api_reporte(
    axum::extract::RawQuery(query): axum::extract::RawQuery,
) -> axum::response::Response {
    use axum::http::{header, HeaderMap, StatusCode};
    use axum::response::IntoResponse;

    let params = api_common::parse_query(query.as_deref());
    // (params.get("formato") or "html").strip().lower()
    let bruto = params.get("formato").map(String::as_str).unwrap_or("");
    let formato = if bruto.is_empty() { "html" } else { bruto };
    let formato = formato.trim().to_lowercase();
    if !matches!(formato.as_str(), "html" | "json" | "zip") {
        return api_common::json_error(400, "Formato no válido: se espera uno de html, json o zip");
    }
    // privacidad: (params.get("privacidad") or "").strip().lower() in ("1","true","si")
    let privacidad = params
        .get("privacidad")
        .map(|s| s.trim().to_lowercase())
        .map(|s| matches!(s.as_str(), "1" | "true" | "si"))
        .unwrap_or(false);
    // IMP-02: IP pública opt-in — `incluir_ip_publica=1|true|si` activa la
    // única llamada saliente del reporte (api.ipify.org); por defecto OFF.
    let incluir_ip_publica = params
        .get("incluir_ip_publica")
        .map(|s| s.trim().to_lowercase())
        .map(|s| matches!(s.as_str(), "1" | "true" | "si"))
        .unwrap_or(false);
    // nota: (params.get("nota") or "")[:400] (el core también lo recorta)
    let nota: String = params
        .get("nota")
        .map(|s| s.chars().take(400).collect())
        .unwrap_or_default();

    // Las consultas lentas (Get-WinEvent, Get-PhysicalDisk, Get-NetTCPConnection)
    // se ejecutan fuera del runtime async con `bloqueante`. El closure devuelve
    // el triple (cuerpo, nombre, tipo-mimetype) o Err con el mensaje del fallo.
    let trabajo = api_common::bloqueante(move || -> Result<(Vec<u8>, String, String), String> {
        if formato == "zip" {
            let (cuerpo, nombre) = generar_zip_reporte(privacidad, incluir_ip_publica, &nota)?;
            return Ok((cuerpo, nombre, "application/zip".to_string()));
        }
        let datos = generar_datos_reporte(privacidad, incluir_ip_publica, &nota);
        if formato == "json" {
            let cuerpo = serde_json::to_string_pretty(&datos)
                .map_err(|e| format!("no se pudo serializar el JSON: {e}"))?
                .into_bytes();
            let nombre = format!("dstforge_diagnostico_{}.json", marca_archivo());
            return Ok((
                cuerpo,
                nombre,
                "application/json; charset=utf-8".to_string(),
            ));
        }
        let cuerpo = renderizar_reporte_html(&datos).into_bytes();
        let nombre = format!("dstforge_diagnostico_{}.html", marca_archivo());
        Ok((cuerpo, nombre, "text/html; charset=utf-8".to_string()))
    })
    .await;

    match trabajo {
        Ok(Ok((cuerpo, nombre, tipo))) => {
            let mut cabeceras = HeaderMap::new();
            cabeceras.insert(header::CONTENT_TYPE, tipo.parse().unwrap());
            cabeceras.insert(
                header::CONTENT_DISPOSITION,
                format!("attachment; filename=\"{nombre}\"")
                    .parse()
                    .unwrap(),
            );
            (StatusCode::OK, cabeceras, cuerpo).into_response()
        }
        Ok(Err(mensaje)) => api_common::json_error(500, &mensaje),
        Err(mensaje) => api_common::json_error(500, &mensaje),
    }
}

// ---------------------------------------------------------------------------
// Pruebas (fuentes inyectadas: no se toca ningún módulo del sistema)
// ---------------------------------------------------------------------------

#[cfg(test)]
mod pruebas {
    use super::*;

    /// Fuentes dobles: valores fijos y controlados (una fuente puede fallar).
    fn fuentes_prueba(fallo_eventos: bool) -> Fuentes {
        Fuentes {
            resumen: Box::new(|| {
                Ok(
                    json!({ "ram_total": 17179869184u64, "ram_usada": 8589934592u64, "ram_libre": 8589934592u64, "ram_pct": 50, "so_edicion": "Windows 11 Pro" }),
                )
            }),
            eventos: Box::new(move || {
                if fallo_eventos {
                    Err("Get-WinEvent no disponible".to_string())
                } else {
                    Ok(Value::Array(vec![
                        json!({ "fecha_iso": "2026-01-01 00:00:00", "categoria": "Sistema", "severidad": "Crítico", "proveedor": "BugCheck", "id": 1001, "mensaje": "BSOD <script>alert(1)</script>" }),
                    ]))
                }
            }),
            discos: Box::new(|| {
                Ok(
                    json!({ "discos": [ { "modelo": "SSD X", "tipo": "NVMe", "gb": 512, "salud": "Healthy", "temperatura_c": 40, "vida_util_pct": 98, "critical_warning": false, "letras": ["C:"] } ] }),
                )
            }),
            drivers: Box::new(|| {
                Ok(
                    json!({ "componentes": { "gpu": [ { "nombre": "GPU & Co", "driver_version": "1.2.3", "antiguedad_txt": "2 años" } ] }, "resumen": { "total": 1, "antiguos": 0 } }),
                )
            }),
            info_red: Box::new(|| {
                Ok(json!({ "adaptador": "Wi-Fi", "ipv4": "192.168.1.45", "dns": ["192.168.1.1"] }))
            }),
            puertos: Box::new(|| {
                Ok(
                    json!({ "conexiones": [ { "puerto_local": 443, "direccion_remota": "192.168.1.99", "proceso": "app.exe" } ] }),
                )
            }),
            ip_publica: Box::new(|| Ok(json!({ "ok": true, "ip": "203.0.113.7" }))),
            admin: false,
        }
    }

    #[test]
    fn privacidad_no_filtra_identidad_ni_red() {
        let fuentes = fuentes_prueba(false);
        let datos = generar_datos_reporte_con(
            &fuentes,
            true,
            false,
            "nota de prueba con USUARIO y DESKTOP-ABC",
        );
        let texto = datos.to_string();
        // meta anonimizada
        assert_eq!(datos["meta"]["usuario"], json!("<USUARIO>"));
        assert_eq!(datos["meta"]["equipo"], json!("<EQUIPO>"));
        // IP pública NO consultada (el doble nunca se invoca en modo privacidad)
        assert_eq!(
            datos["red"]["ip_publica"],
            json!({ "ok": false, "ip": null, "oculto_privacidad": true })
        );
        // IPv4 privada enmascarada conservando dos octetos
        assert!(
            texto.contains("192.168.x.x"),
            "la IPv4 privada debe enmascararse: {texto}"
        );
        assert!(
            !texto.contains("192.168.1.45"),
            "no debe quedar la IPv4 real"
        );
        assert!(
            !texto.contains("192.168.1.99"),
            "no debe quedar la IPv4 remota"
        );
        // IP pública real y ruta de perfil no aparecen
        assert!(
            !texto.contains("203.0.113.7"),
            "la IP pública no debe consultarse"
        );
        // La nota también se sanea (usuario/equipo reales presentes en ella)
        assert!(
            texto.contains("<USUARIO>"),
            "la nota debe sanearse: {texto}"
        );
    }

    #[test]
    fn sanear_texto_reglas() {
        // Rutas de perfil -> <USUARIO>
        assert_eq!(
            sanear_texto(r"C:\Users\pepe\AppData\Local\Temp\x.log", "otro", "EQ"),
            "<USUARIO>\\AppData\\Local\\Temp\\x.log"
        );
        // Nombre de usuario suelto (>=3 chars, word-boundary, case-insensitive)
        assert_eq!(sanear_texto("hola pepe!", "pepe", "EQ"), "hola <USUARIO>!");
        // Nombres cortos (<3 chars) NO se sustituyen por casualidad
        assert_eq!(sanear_texto("hola al!", "al", "EQ"), "hola al!");
        // IPv4 privadas enmascaradas; conservadas y públicas intactas
        assert_eq!(sanear_ipv4("10.1.2.3"), "10.1.x.x");
        assert_eq!(sanear_ipv4("172.20.5.6"), "172.20.x.x");
        assert_eq!(sanear_ipv4("169.254.7.8"), "169.254.x.x");
        assert_eq!(sanear_ipv4("127.0.0.1"), "127.0.0.1");
        assert_eq!(sanear_ipv4("0.0.0.0"), "0.0.0.0");
        assert_eq!(sanear_ipv4("8.8.8.8"), "8.8.8.8");
        // Octetos >255 no son IPv4 válidos: no se tocan
        assert_eq!(sanear_ipv4("999.1.1.1"), "999.1.1.1");
    }

    #[test]
    fn html_escapa_todo_lo_dinamico() {
        let fuentes = fuentes_prueba(false);
        let datos = generar_datos_reporte_con(&fuentes, false, false, "");
        let html = renderizar_reporte_html(&datos);
        // El <script> del evento debe aparecer como texto escapado, nunca crudo
        assert!(html.contains("&lt;script&gt;"), "el script debe escaparse");
        assert!(!html.contains("<script>"), "no puede quedar <script> crudo");
        assert!(html.contains("&amp;"), "la & del nombre debe escaparse");
        // Estructura básica del documento
        assert!(html.starts_with("<!DOCTYPE html>"));
        assert!(html.contains("Generado por DSTForge"));
        // El punto final va FUERA del paréntesis: «...(sin envío a ningún
        // servidor).» (pie de página exacto del reporte AAL).
        assert!(html.contains("reporte de diagnóstico local (sin envío a ningún servidor)."));
    }

    #[test]
    fn zip_contiene_html_y_json_validos() {
        use std::io::Read;
        let fuentes = fuentes_prueba(false);
        let (bytes, nombre) =
            generar_zip_reporte_con(&fuentes, false, false, "x").expect("zip generado");
        assert!(nombre.starts_with("dstforge_diagnostico_"));
        assert!(nombre.ends_with(".zip"));
        let mut archivo = zip::ZipArchive::new(std::io::Cursor::new(bytes)).expect("zip legible");
        assert_eq!(archivo.len(), 2);
        let mut html = String::new();
        archivo
            .by_name("reporte_dstforge.html")
            .unwrap()
            .read_to_string(&mut html)
            .unwrap();
        assert!(html.starts_with("<!DOCTYPE html>"));
        let mut json_txt = String::new();
        archivo
            .by_name("reporte_dstforge.json")
            .unwrap()
            .read_to_string(&mut json_txt)
            .unwrap();
        let datos: Value = serde_json::from_str(&json_txt).expect("JSON válido");
        assert_eq!(datos["meta"]["app"], json!("DSTForge"));
    }

    #[test]
    fn fuente_fallida_no_aborta_el_reporte() {
        let fuentes = fuentes_prueba(true);
        let datos = generar_datos_reporte_con(&fuentes, false, false, "");
        // La sección de eventos registra el error limpio, el resto se genera.
        let eventos = &datos["eventos_criticos"];
        assert_eq!(eventos["ok"], json!(false));
        assert_eq!(eventos["eventos"], json!([]));
        assert!(eventos["error"].as_str().unwrap().contains("Get-WinEvent"));
        // Las demás secciones intactas
        assert_eq!(datos["sistema"]["so_edicion"], json!("Windows 11 Pro"));
        // Y el HTML también se genera (con el aviso correspondiente)
        let html = renderizar_reporte_html(&datos);
        assert!(html.contains("No se pudieron leer los eventos"));
    }

    /// IMP-09: `campo_kv` escapa UNA sola vez (el llamador ya no pre-escapa),
    /// así que «<USUARIO>» sale como entidad sin el doble escape que en el
    /// Modo Privacidad mostraba «&lt;USUARIO&gt;» literal.
    #[test]
    fn campo_kv_escapa_una_sola_vez() {
        let valor = str_o_vacio(Some(&json!("<USUARIO>")));
        assert_eq!(valor, "<USUARIO>");
        let html = campo_kv("Usuario", &valor);
        assert!(
            html.contains("<div class=\"val\">&lt;USUARIO&gt;</div>"),
            "{html}"
        );
        assert!(!html.contains("&amp;lt;"), "doble escape: {html}");
        // Comparación con el camino antiguo (pre-escape + escape interno).
        let doble = campo_kv("Usuario", &esc_valor(Some(&json!("<USUARIO>"))));
        assert!(doble.contains("&amp;lt;USUARIO&amp;gt;"), "{doble}");
    }

    /// IMP-09: `critical_warning` llega como entero desde `nvme_smart.rs`;
    /// la alerta debe salir con 1 (y no con 0).
    #[test]
    fn critical_warning_entero_activa_la_alerta() {
        assert!(critical_warning_alerta(Some(&json!(1))));
        assert!(critical_warning_alerta(Some(&json!(0x11))));
        assert!(!critical_warning_alerta(Some(&json!(0))));
        assert!(!critical_warning_alerta(Some(&json!(null))));
        assert!(!critical_warning_alerta(None));
        // Tolerado para lecturas ya normalizadas a bool.
        assert!(critical_warning_alerta(Some(&json!(true))));
        assert!(!critical_warning_alerta(Some(&json!(false))));
    }

    #[test]
    fn marca_archivo_en_solo_digitos_y_guion_bajo() {
        let marca = marca_archivo();
        assert_eq!(marca.len(), 15, "formato YYYYMMDD_HHMMSS: {marca}");
        assert!(marca.chars().take(8).all(|c| c.is_ascii_digit()));
        assert_eq!(marca.chars().nth(8).unwrap(), '_');
        assert!(marca.chars().skip(9).all(|c| c.is_ascii_digit()));
    }
}
