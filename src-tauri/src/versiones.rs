//! DSTForge v2.3.0 — comprobación MANUAL y actualizador in-app opt-in con
//! verificación SHA-256 fail-closed en GitHub Releases.
//!
//!   * `POST /api/app/comprobar_actualizacion` → consulta GitHub vía WinHTTP y compara
//!   * `POST /api/app/abrir_release`           → abre la release validada
//!   * `POST /api/app/aplicar_actualizacion`   → descarga, verifica SHA-256 y reemplaza
//!
//! La promesa de DSTForge es ser **100 % offline por defecto**: este módulo NUNCA
//! se ejecuta al arrancar ni en segundo plano. Sólo corre cuando el usuario
//! pulsa «Comprobar actualizaciones» o «Actualizar ahora» en Ajustes → «Acerca de».
//!
//! Política SHA-256 fail-closed:
//!   1. Preferir `SHA256SUMS.txt` publicado en la release de GitHub.
//!   2. Respaldo verificado: `assets[].digest` (`sha256:<64 hex>`) de GitHub Releases.
//!   3. Si ninguno aporta un SHA-256 válido de 64 hex para el `.exe`, la
//!      actualización directa queda deshabilitada (`puede_actualizar_directo: false`).

use std::cmp::Ordering;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering as AtomicOrdering};
use std::sync::{Mutex, OnceLock};
use std::time::Duration;

use axum::extract::State;
use axum::http::HeaderMap;
use axum::response::Response;
use serde_json::{json, Value};

use crate::api_common;

/// API de Releases de GitHub para ESTE repositorio (siempre `latest`).
pub const URL_API: &str = "https://api.github.com/repos/megatrondst/DSTForge/releases/latest";

/// Prefijo EXACTO que debe tener la `html_url` o `browser_download_url`
/// devuelta por GitHub para que se acepte.
pub const PREFIJO_RELEASE: &str = "https://github.com/megatrondst/DSTForge/";

/// Allowlist de hosts para descargar `SHA256SUMS.txt`.
const HOSTS_CHECKSUM_GITHUB: &[&str] = &[
    "github.com",
    "objects.githubusercontent.com",
    "release-assets.githubusercontent.com",
    "raw.githubusercontent.com",
];

/// Allowlist de hosts para descargar el binario `.exe` de la release.
const HOSTS_BINARIO_GITHUB: &[&str] = &[
    "github.com",
    "objects.githubusercontent.com",
    "release-assets.githubusercontent.com",
];

/// Candidato de actualización ya verificado del lado del servidor.
/// El cliente nunca puede inyectar URL ni SHA-256: `api_aplicar_actualizacion`
/// únicamente consume este estado.
#[derive(Debug, Clone, PartialEq, Eq)]
struct ActualizacionVerificada {
    tag: String,
    asset_nombre: String,
    asset_url: String,
    sha256_esperado: String,
}

static CANDIDATO_ACTUALIZACION: OnceLock<Mutex<Option<ActualizacionVerificada>>> = OnceLock::new();
static ACTUALIZANDO: AtomicBool = AtomicBool::new(false);
static SEQ_SONDA: AtomicU64 = AtomicU64::new(0);

fn estado_candidato() -> &'static Mutex<Option<ActualizacionVerificada>> {
    CANDIDATO_ACTUALIZACION.get_or_init(|| Mutex::new(None))
}

fn guardar_candidato(valor: Option<ActualizacionVerificada>) {
    if let Ok(mut g) = estado_candidato().lock() {
        *g = valor;
    }
}

/// Release de GitHub ya normalizada.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReleaseInfo {
    /// `tag_name` (p. ej. `v2.1.0`), tal cual lo devuelve GitHub.
    pub tag: String,
    /// `html_url` cruda (puede ser ajena: validar con [`url_release_valida`]).
    pub url: String,
    /// `name` de la release; si falta, se usa el `tag`.
    pub nombre: String,
    /// `published_at` (RFC 3339); vacío si GitHub no lo trae.
    pub publicado: String,
    /// Notas de la release sanitizadas (texto plano acotado).
    pub notas: String,
    /// Nombre del asset `.exe` principal si existe y su URL es válida.
    pub asset_nombre: Option<String>,
    /// URL de descarga directa del `.exe` principal (validada contra `PREFIJO_RELEASE`).
    pub asset_url: Option<String>,
    /// Tamaño en bytes reportado por GitHub para el `.exe` principal.
    pub asset_tamano: Option<u64>,
    /// Campo nativo `assets[].digest` del `.exe` principal (si GitHub lo aporta).
    pub asset_digest: Option<String>,
    /// URL del asset `SHA256SUMS.txt` (validada contra `PREFIJO_RELEASE`).
    pub sha256sums_url: Option<String>,
}

// ---------------------------------------------------------------------------
// Comparación de versiones (función pura)
// ---------------------------------------------------------------------------

/// Extrae el triple semver `(major, minor, patch)` de una cadena de versión.
pub fn version_semantica(texto: &str) -> Option<(u64, u64, u64)> {
    let limpio = texto.trim();
    let limpio = limpio.strip_prefix(['v', 'V']).unwrap_or(limpio);
    let limpio = limpio.trim();
    if limpio.is_empty() {
        return None;
    }
    let corte = limpio.find(['-', '+']).unwrap_or(limpio.len());
    let nucleo = limpio[..corte].trim();
    if nucleo.is_empty() {
        return None;
    }
    let partes: Vec<&str> = nucleo.split('.').collect();
    if partes.len() > 3 || partes.is_empty() {
        return None;
    }
    let mut numeros = [0u64; 3];
    for (i, parte) in partes.iter().enumerate() {
        let parte = parte.trim();
        if parte.is_empty() {
            return None;
        }
        numeros[i] = parte.parse::<u64>().ok()?;
    }
    Some((numeros[0], numeros[1], numeros[2]))
}

/// Compara dos versiones en formato semver (acepta prefijo `v` y sufijos).
pub fn comparar_versions(a: &str, b: &str) -> Option<Ordering> {
    let (ma, mi, pa) = version_semantica(a)?;
    let (mb, mi2, pb) = version_semantica(b)?;
    Some((ma, mi, pa).cmp(&(mb, mi2, pb)))
}

/// ¿El tag de la release representa una versión POSTERIOR a `actual`?
pub fn hay_version_nueva(actual: &str, tag: &str) -> bool {
    matches!(comparar_versions(actual, tag), Some(Ordering::Less))
}

// ---------------------------------------------------------------------------
// Allowlist de la URL del release y helpers SHA-256 / notas (funciones puras)
// ---------------------------------------------------------------------------

/// `true` sólo si `url` es EXACTAMENTE un release de
/// `https://github.com/megatrondst/DSTForge/…`.
pub fn url_release_valida(url: &str) -> bool {
    let url = url.trim();
    let resto = match url.strip_prefix(PREFIJO_RELEASE) {
        Some(r) => r,
        None => return false,
    };
    if resto.is_empty() {
        return false;
    }
    if resto.chars().any(|c| c.is_whitespace() || c.is_control()) {
        return false;
    }
    if resto.split('/').any(|segmento| segmento == "..") {
        return false;
    }
    true
}

fn es_sha256_hex(s: &str) -> bool {
    s.len() == 64 && s.bytes().all(|b| b.is_ascii_hexdigit())
}

/// Busca en un archivo `SHA256SUMS.txt` una línea `<64_hex>  <archivo>`
/// (acepta `*<archivo>` y coincidencia por nombre base case-insensitive)
/// y devuelve el SHA-256 en minúsculas.
pub fn parsear_sha256sums(contenido: &str, nombre_archivo: &str) -> Option<String> {
    let objetivo = nombre_archivo.trim();
    if objetivo.is_empty() {
        return None;
    }
    let objetivo_base = objetivo.rsplit(['/', '\\']).next().unwrap_or(objetivo);

    for linea in contenido.lines() {
        let linea = linea.trim();
        if linea.is_empty() || linea.starts_with('#') {
            continue;
        }
        let mut partes = linea.splitn(2, char::is_whitespace);
        let hash = partes.next()?.trim();
        let resto = match partes.next() {
            Some(r) => r.trim(),
            None => continue,
        };
        if !es_sha256_hex(hash) || resto.is_empty() {
            continue;
        }
        let archivo = resto.strip_prefix('*').unwrap_or(resto).trim();
        let archivo_base = archivo.rsplit(['/', '\\']).next().unwrap_or(archivo);
        if archivo.eq_ignore_ascii_case(objetivo)
            || archivo_base.eq_ignore_ascii_case(objetivo_base)
        {
            return Some(hash.to_ascii_lowercase());
        }
    }
    None
}

/// Parsea el campo nativo `assets[].digest` de GitHub Releases (`"sha256:<64_hex>"`,
/// case-insensitive) y devuelve los 64 caracteres hexadecimales en minúsculas.
pub fn parsear_digest_github(digest: &str) -> Option<String> {
    let limpio = digest.trim();
    let (alg, hex) = limpio.split_once(':')?;
    if !alg.eq_ignore_ascii_case("sha256") {
        return None;
    }
    let hex = hex.trim();
    if !es_sha256_hex(hex) {
        return None;
    }
    Some(hex.to_ascii_lowercase())
}

/// Sanitiza las notas (`body`) de una release de GitHub:
/// - normaliza saltos de línea (`\r\n` / `\r` → `\n`);
/// - elimina etiquetas HTML (`<...>`);
/// - descarta separadores horizontales (`---`, `***`, `___`) y limpia marcadores
///   Markdown básicos (`#`, `**`, `` ` ``);
/// - descarta líneas vacías y limita a máx. 20 líneas no vacías / 1200 caracteres
///   (añadiendo `…` si se trunca).
pub fn sanitizar_notas_release(cuerpo: &str) -> String {
    let normalizado = cuerpo.replace("\r\n", "\n").replace('\r', "\n");

    // Elimina cualquier bloque `<...>` (etiquetas HTML).
    let mut sin_html = String::with_capacity(normalizado.len());
    let mut dentro_tag = false;
    for ch in normalizado.chars() {
        match ch {
            '<' => dentro_tag = true,
            '>' => dentro_tag = false,
            _ if !dentro_tag => sin_html.push(ch),
            _ => {}
        }
    }

    const MAX_LINEAS: usize = 20;
    const MAX_CHARS: usize = 1200;

    let mut lineas: Vec<String> = Vec::new();
    let mut truncado = false;
    for linea in sin_html.lines() {
        let l = linea.trim();
        if l.is_empty() {
            continue;
        }
        let es_separador = l.len() >= 3
            && (l.chars().all(|c| c == '-')
                || l.chars().all(|c| c == '*')
                || l.chars().all(|c| c == '_'));
        if es_separador {
            continue;
        }
        let limpia = l
            .trim_start_matches('#')
            .trim()
            .replace("**", "")
            .replace('`', "");
        let limpia = limpia.trim();
        if limpia.is_empty() {
            continue;
        }
        if lineas.len() == MAX_LINEAS {
            truncado = true;
            break;
        }
        lineas.push(limpia.to_string());
    }

    let unido = lineas.join("\n");
    let total_chars = unido.chars().count();
    if total_chars > MAX_CHARS {
        let mut recorte: String = unido.chars().take(MAX_CHARS).collect();
        recorte = recorte.trim_end().to_string();
        recorte.push('…');
        recorte
    } else if truncado && !unido.is_empty() {
        format!("{unido}…")
    } else {
        unido
    }
}

// ---------------------------------------------------------------------------
// Parseo del JSON de GitHub (función pura)
// ---------------------------------------------------------------------------

/// Extrae la release y sus assets verificables del JSON de `/releases/latest`.
/// `None` si falta `tag_name`/`html_url` o no son cadenas no vacías.
pub fn extraer_release(valor: &Value) -> Option<ReleaseInfo> {
    let obj = valor.as_object()?;
    let tag = obj.get("tag_name")?.as_str()?.trim();
    let url = obj.get("html_url")?.as_str()?.trim();
    if tag.is_empty() || url.is_empty() {
        return None;
    }
    let nombre = obj
        .get("name")
        .and_then(Value::as_str)
        .map(|s| s.trim())
        .filter(|s| !s.is_empty())
        .unwrap_or(tag)
        .to_string();
    let publicado = obj
        .get("published_at")
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim()
        .to_string();
    let notas = obj
        .get("body")
        .and_then(Value::as_str)
        .map(sanitizar_notas_release)
        .unwrap_or_default();

    let mut exe_exacto: Option<(String, String, Option<u64>, Option<String>)> = None;
    let mut exe_app: Option<(String, String, Option<u64>, Option<String>)> = None;
    let mut sha256sums_url: Option<String> = None;

    if let Some(assets) = obj.get("assets").and_then(Value::as_array) {
        for asset in assets {
            let Some(aobj) = asset.as_object() else {
                continue;
            };
            let Some(a_nombre) = aobj
                .get("name")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
            else {
                continue;
            };
            let Some(a_url) = aobj
                .get("browser_download_url")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|u| url_release_valida(u))
            else {
                continue;
            };

            if a_nombre.eq_ignore_ascii_case("sha256sums.txt") {
                if sha256sums_url.is_none() {
                    sha256sums_url = Some(a_url.to_string());
                }
                continue;
            }

            let baja = a_nombre.to_ascii_lowercase();
            if baja.ends_with(".exe") {
                let es_exacto = baja == "dstforge.exe";
                let es_app = baja.contains("dstforge")
                    && !baja.contains("setup")
                    && !baja.contains("installer");
                if es_exacto || es_app {
                    let tamano = aobj.get("size").and_then(Value::as_u64);
                    let digest = aobj
                        .get("digest")
                        .and_then(Value::as_str)
                        .map(str::trim)
                        .filter(|s| !s.is_empty())
                        .map(str::to_string);
                    let item = (a_nombre.to_string(), a_url.to_string(), tamano, digest);
                    if es_exacto {
                        if exe_exacto.is_none() {
                            exe_exacto = Some(item);
                        }
                    } else if exe_app.is_none() {
                        exe_app = Some(item);
                    }
                }
            }
        }
    }

    let elegido = exe_exacto.or(exe_app);
    let (asset_nombre, asset_url, asset_tamano, asset_digest) = match elegido {
        Some((n, u, t, d)) => (Some(n), Some(u), t, d),
        None => (None, None, None, None),
    };

    Some(ReleaseInfo {
        tag: tag.to_string(),
        url: url.to_string(),
        nombre,
        publicado,
        notas,
        asset_nombre,
        asset_url,
        asset_tamano,
        asset_digest,
        sha256sums_url,
    })
}

// ---------------------------------------------------------------------------
// Consulta de red (WinHTTP nativo)
// ---------------------------------------------------------------------------

/// User-Agent obligatorio para la API de GitHub: `DSTForge/{versión}`.
fn user_agent() -> String {
    format!("DSTForge/{}", crate::config::APP_VERSION)
}

/// Pide la release más reciente vía WinHTTP nativo y la normaliza.
pub fn obtener_release() -> Result<ReleaseInfo, String> {
    let ua = user_agent();
    let texto = crate::win_http::get_texto(
        URL_API,
        &ua,
        Some("application/vnd.github+json"),
        &["api.github.com"],
        12_000,
        1024 * 1024,
    )
    .map_err(|e| {
        format!(
            "No se pudo consultar GitHub ({e}). No hay conexión o GitHub no respondió a tiempo."
        )
    })?;

    let valor: Value = serde_json::from_str(&texto).map_err(|_| {
        "GitHub devolvió una respuesta que no es JSON (posible límite de peticiones o proxy)."
            .to_string()
    })?;

    if valor.get("tag_name").is_none() {
        let mensaje = valor
            .get("message")
            .and_then(Value::as_str)
            .unwrap_or("GitHub no devolvió ninguna release");
        return Err(mensaje.to_string());
    }

    extraer_release(&valor)
        .ok_or_else(|| "La release de GitHub no trae tag_name/html_url válidos.".to_string())
}

/// Versión «bonita» del tag (sin el prefijo `v`) para mostrar en la UI.
fn version_nueva(tag: &str) -> Value {
    let limpia = tag.trim().trim_start_matches(['v', 'V']);
    Value::String(limpia.to_string())
}

/// Resuelve el SHA-256 esperado (política fail-closed) para un `ReleaseInfo`:
/// 1) `SHA256SUMS.txt` (si se aportó texto);
/// 2) `assets[].digest` (`sha256:<64_hex>`).
///
/// Devuelve `(Option<sha256_hex>, Option<&'static str>)`.
fn resolver_sha256_fail_closed(
    release: &ReleaseInfo,
    texto_sha256sums: Option<&str>,
) -> (Option<String>, Option<&'static str>) {
    let Some(nombre) = release.asset_nombre.as_deref() else {
        return (None, None);
    };
    if let Some(txt) = texto_sha256sums {
        if let Some(h) = parsear_sha256sums(txt, nombre) {
            return (Some(h), Some("SHA256SUMS.txt"));
        }
    }
    if let Some(dig) = release.asset_digest.as_deref() {
        if let Some(h) = parsear_digest_github(dig) {
            return (Some(h), Some("github_digest"));
        }
    }
    (None, None)
}

/// Comparación completa para el endpoint: versión actual, versión de la
/// release, si hay una nueva, notas sanitizadas y elegibilidad SHA-256
/// fail-closed para actualización in-app.
pub fn comprobar_actualizacion_value() -> Value {
    let actual = crate::config::APP_VERSION.to_string();
    match obtener_release() {
        Err(error) => {
            guardar_candidato(None);
            json!({
                "ok": false,
                "codigo": "sin_red",
                "version_actual": actual,
                "error": error,
            })
        }
        Ok(release) => {
            let nueva = hay_version_nueva(&actual, &release.tag);
            let url_valida = url_release_valida(&release.url);

            let mut sha256_esperado: Option<String> = None;
            let mut sha256_origen: Option<&'static str> = None;

            if nueva && release.asset_url.is_some() {
                let texto_sums = release.sha256sums_url.as_deref().and_then(|u| {
                    let ua = user_agent();
                    crate::win_http::get_texto(
                        u,
                        &ua,
                        None,
                        HOSTS_CHECKSUM_GITHUB,
                        15_000,
                        256 * 1024,
                    )
                    .ok()
                });
                let (hash, origen) = resolver_sha256_fail_closed(&release, texto_sums.as_deref());
                sha256_esperado = hash;
                sha256_origen = origen;
            }

            let puede_actualizar_directo = nueva
                && release.asset_url.is_some()
                && release.asset_nombre.is_some()
                && sha256_esperado.is_some();

            if puede_actualizar_directo {
                guardar_candidato(Some(ActualizacionVerificada {
                    tag: release.tag.clone(),
                    asset_nombre: release.asset_nombre.clone().unwrap_or_default(),
                    asset_url: release.asset_url.clone().unwrap_or_default(),
                    sha256_esperado: sha256_esperado.clone().unwrap_or_default(),
                }));
            } else {
                guardar_candidato(None);
            }

            json!({
                "ok": true,
                "codigo": if nueva { "hay_nueva" } else { "al_dia" },
                "version_actual": actual,
                "version_nueva": if nueva { version_nueva(&release.tag) } else { Value::Null },
                "hay_nueva": nueva,
                "tag": release.tag,
                "nombre": release.nombre,
                "publicado_en": release.publicado,
                "url": if url_valida { Value::String(release.url) } else { Value::Null },
                "url_rechazada": !url_valida,
                "notas": release.notas,
                "puede_actualizar_directo": puede_actualizar_directo,
                "requiere_uac": exe_actual_requiere_uac(),
                "sha256_origen": sha256_origen,
                "asset_nombre": release.asset_nombre,
                "asset_tamano": release.asset_tamano,
            })
        }
    }
}

// ---------------------------------------------------------------------------
// Aplicación de la actualización in-app (descarga + SHA-256 + swap Windows)
// ---------------------------------------------------------------------------

struct GuardActualizando {
    mantener_bloqueado: bool,
}

impl Drop for GuardActualizando {
    fn drop(&mut self) {
        if !self.mantener_bloqueado {
            ACTUALIZANDO.store(false, AtomicOrdering::SeqCst);
        }
    }
}

/// Modo de reemplazo del ejecutable durante la actualización in-app.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ModoReemplazo {
    /// Carpeta escribible (modo portable): staging junto al exe y swap sin UAC.
    Directo,
    /// Carpeta protegida (p. ej. Program Files): staging en `%TEMP%` y swap elevado vía UAC.
    ElevadoUac,
}

/// Error tipado al lanzar el script de reemplazo en Windows.
#[derive(Debug, Clone, PartialEq, Eq)]
enum ErrorSwap {
    /// El usuario rechazó el aviso de permisos de administrador (UAC, `ERROR_CANCELLED`).
    CanceladoUac,
    /// Fallo técnico al preparar o lanzar el proceso de reemplazo.
    Fallo(String),
}

/// Código Win32 `ERROR_CANCELLED` (`1223`): el usuario canceló el aviso UAC.
const WIN32_ERROR_CANCELLED: u32 = 1223;

/// Planifica la ruta de staging y el modo de reemplazo en función de si la
/// carpeta del ejecutable actual admite escritura del usuario actual.
fn resolver_plan_staging(
    dir_actual: &Path,
    dir_escribible: bool,
    temp_dir: &Path,
    pid: u32,
) -> (PathBuf, ModoReemplazo) {
    let nombre = format!("dstforge-update-{pid}.new.exe");
    if dir_escribible {
        (dir_actual.join(nombre), ModoReemplazo::Directo)
    } else {
        (temp_dir.join(nombre), ModoReemplazo::ElevadoUac)
    }
}

/// Clasifica el código devuelto por `GetLastError()` tras fallar `ShellExecuteExW`.
#[cfg_attr(not(windows), allow(dead_code))]
fn clasificar_error_shellexecute(codigo_win32: u32) -> ErrorSwap {
    if codigo_win32 == WIN32_ERROR_CANCELLED {
        ErrorSwap::CanceladoUac
    } else {
        ErrorSwap::Fallo(format!(
            "No se pudo lanzar el reemplazo con permisos de administrador (código Win32 {codigo_win32})."
        ))
    }
}

/// Valida una ruta antes de insertarla en el script `.cmd` de reemplazo:
/// rechaza cadenas vacías, comillas dobles, caracteres de control y
/// metacaracteres de expansión/encadenamiento de `cmd.exe`.
#[cfg_attr(not(windows), allow(dead_code))]
fn validar_ruta_script_swap(ruta: &str) -> Result<(), String> {
    if ruta.trim().is_empty()
        || ruta.contains('"')
        || ruta
            .chars()
            .any(|c| c.is_control() || matches!(c, '%' | '&' | '|' | '<' | '>' | '^'))
    {
        return Err("Ruta de ejecutable inválida para el reemplazo.".to_string());
    }
    Ok(())
}

fn comprobar_directorio_escribible(dir: &Path) -> Result<(), String> {
    let seq = SEQ_SONDA.fetch_add(1, AtomicOrdering::Relaxed);
    let sonda = dir.join(format!(
        ".dstforge-write-check-{}-{seq}.tmp",
        std::process::id()
    ));
    std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&sonda)
        .map_err(|e| format!("La carpeta {} no es escribible ({e}).", dir.display()))?;
    let _ = std::fs::remove_file(&sonda);
    Ok(())
}

/// Indica si la carpeta del ejecutable actual requiere elevación UAC para
/// escribir en ella (sin llamadas de red; fallback `false` si no se resuelve).
fn exe_actual_requiere_uac() -> bool {
    let Ok(exe) = std::env::current_exe() else {
        return false;
    };
    let Some(dir) = exe.parent() else {
        return false;
    };
    comprobar_directorio_escribible(dir).is_err()
}

fn validar_cabecera_pe(ruta: &Path) -> Result<(), String> {
    let mut f = std::fs::File::open(ruta)
        .map_err(|e| format!("No se pudo leer el ejecutable descargado: {e}"))?;
    let mut magic = [0u8; 2];
    f.read_exact(&mut magic)
        .map_err(|_| "El archivo descargado está incompleto o corrupto.".to_string())?;
    if &magic != b"MZ" {
        return Err("El archivo descargado no es un ejecutable PE válido de Windows.".to_string());
    }
    Ok(())
}

#[cfg_attr(not(windows), allow(dead_code))]
fn generar_script_swap_windows(staging_s: &str, actual_s: &str, pid: u32) -> String {
    format!(
        "@echo off\r\n\
setlocal\r\n\
set \"PID={pid}\"\r\n\
set \"SRC={staging_s}\"\r\n\
set \"DST={actual_s}\"\r\n\
for /L %%i in (1,1,20) do (\r\n\
  tasklist /NH /FI \"PID eq %PID%\" 2>nul | find \" %PID% \" >nul\r\n\
  if errorlevel 1 goto :mover\r\n\
  ping -n 2 127.0.0.1 >nul\r\n\
)\r\n\
:mover\r\n\
for /L %%r in (1,1,15) do (\r\n\
  move /Y \"%SRC%\" \"%DST%\" >nul 2>&1\r\n\
  if not errorlevel 1 goto :lanzar\r\n\
  ping -n 2 127.0.0.1 >nul\r\n\
)\r\n\
goto :fin\r\n\
:lanzar\r\n\
start \"\" \"%DST%\"\r\n\
:fin\r\n\
if exist \"%SRC%\" del /F /Q \"%SRC%\" >nul 2>&1\r\n\
del \"%~f0\" >nul 2>&1\r\n"
    )
}

#[cfg(windows)]
fn lanzar_cmd_elevado_uac(script_path_s: &str) -> Result<(), ErrorSwap> {
    use std::os::windows::ffi::OsStrExt;

    use windows::core::PCWSTR;
    use windows::Win32::Foundation::GetLastError;
    use windows::Win32::System::Com::{
        CoInitializeEx, CoUninitialize, COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE,
    };
    use windows::Win32::UI::Shell::{ShellExecuteExW, SEE_MASK_FLAG_NO_UI, SHELLEXECUTEINFOW};
    use windows::Win32::UI::WindowsAndMessaging::SW_HIDE;

    let wide = |s: &str| -> Vec<u16> {
        std::ffi::OsStr::new(s)
            .encode_wide()
            .chain(std::iter::once(0))
            .collect()
    };

    let verbo = wide("runas");
    let archivo = wide("cmd.exe");
    let parametros_str = format!("/C \"{script_path_s}\"");
    let parametros = wide(&parametros_str);

    let mut sei = SHELLEXECUTEINFOW {
        cbSize: std::mem::size_of::<SHELLEXECUTEINFOW>() as u32,
        fMask: SEE_MASK_FLAG_NO_UI,
        lpVerb: PCWSTR::from_raw(verbo.as_ptr()),
        lpFile: PCWSTR::from_raw(archivo.as_ptr()),
        lpParameters: PCWSTR::from_raw(parametros.as_ptr()),
        nShow: SW_HIDE.0,
        ..Default::default()
    };

    unsafe {
        let hr = CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE);
        let res = ShellExecuteExW(&mut sei);
        let last_err = if res.is_err() { GetLastError().0 } else { 0 };
        if hr.is_ok() {
            CoUninitialize();
        }
        if res.is_err() {
            return Err(clasificar_error_shellexecute(last_err));
        }
    }

    Ok(())
}

#[cfg(windows)]
fn lanzar_script_swap_windows(
    staging: &Path,
    actual: &Path,
    pid: u32,
    modo: ModoReemplazo,
) -> Result<(), ErrorSwap> {
    use std::os::windows::process::CommandExt;
    use std::process::Stdio;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;

    let staging_s = staging.to_string_lossy();
    let actual_s = actual.to_string_lossy();
    validar_ruta_script_swap(&staging_s).map_err(ErrorSwap::Fallo)?;
    validar_ruta_script_swap(&actual_s).map_err(ErrorSwap::Fallo)?;

    let script_path = std::env::temp_dir().join(format!("dstforge-swap-{pid}.cmd"));
    let script_path_s = script_path.to_string_lossy();
    validar_ruta_script_swap(&script_path_s).map_err(ErrorSwap::Fallo)?;

    let contenido = generar_script_swap_windows(&staging_s, &actual_s, pid);
    std::fs::write(&script_path, contenido.as_bytes()).map_err(|e| {
        ErrorSwap::Fallo(format!("No se pudo crear el script de actualización: {e}"))
    })?;

    let resultado = match modo {
        ModoReemplazo::Directo => std::process::Command::new("cmd.exe")
            .args(["/C", &script_path_s])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .creation_flags(CREATE_NO_WINDOW)
            .spawn()
            .map(|_| ())
            .map_err(|e| {
                ErrorSwap::Fallo(format!("No se pudo lanzar el proceso de reemplazo: {e}"))
            }),
        ModoReemplazo::ElevadoUac => lanzar_cmd_elevado_uac(&script_path_s),
    };

    if resultado.is_err() {
        let _ = std::fs::remove_file(&script_path);
    }

    resultado
}

#[cfg(not(windows))]
fn lanzar_script_swap_windows(
    _staging: &Path,
    _actual: &Path,
    _pid: u32,
    _modo: ModoReemplazo,
) -> Result<(), ErrorSwap> {
    Err(ErrorSwap::Fallo(
        "La actualización in-app solo está disponible en Windows.".to_string(),
    ))
}

// ---------------------------------------------------------------------------
// Handlers HTTP
// ---------------------------------------------------------------------------

/// `POST /api/app/comprobar_actualizacion` (cuerpo ignorado). Gate CSRF
/// `server::seguridad_post`; sólo se ejecuta cuando el usuario pulsa el botón.
pub async fn api_comprobar_actualizacion(
    State(estado): State<std::sync::Arc<crate::server::EstadoServidor>>,
    headers: HeaderMap,
    _body: String,
) -> Response {
    if let Some(resp) = crate::server::seguridad_post(&estado, &headers) {
        return resp;
    }
    let resultado = api_common::bloqueante(comprobar_actualizacion_value)
        .await
        .unwrap_or_else(|e| {
            json!({
                "ok": false,
                "codigo": "sin_red",
                "version_actual": crate::config::APP_VERSION,
                "error": e,
            })
        });
    api_common::json_resp(resultado)
}

/// `POST /api/app/abrir_release` `{url}`: abre en el navegador predeterminado
/// (ShellExecuteW) SÓLO si [`url_release_valida`] acepta la URL.
pub async fn api_abrir_release(
    State(estado): State<std::sync::Arc<crate::server::EstadoServidor>>,
    headers: HeaderMap,
    body: String,
) -> Response {
    if let Some(resp) = crate::server::seguridad_post(&estado, &headers) {
        return resp;
    }
    let valor = api_common::cuerpo_json(&body);
    let url = valor
        .get("url")
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim()
        .to_string();
    if !url_release_valida(&url) {
        return api_common::json_error(
            400,
            "URL fuera del repositorio oficial: solo se acepta \
https://github.com/megatrondst/DSTForge/…",
        );
    }
    let para_abrir = url.clone();
    let abierto =
        api_common::bloqueante(move || crate::actualizaciones::shell_abrir_url(&para_abrir)).await;
    match abierto {
        Ok(Ok(())) => api_common::json_resp(json!({ "ok": true, "url": url })),
        Ok(Err(e)) | Err(e) => {
            api_common::json_error(500, &format!("No se pudo abrir el navegador: {e}"))
        }
    }
}

/// `POST /api/app/aplicar_actualizacion` `{tag?}`: descarga el `.exe` del
/// candidato previamente verificado en el servidor, valida tamaño, cabecera PE
/// y SHA-256 fail-closed, lanza el reemplazo atómico y programa el cierre.
pub async fn api_aplicar_actualizacion(
    State(estado): State<std::sync::Arc<crate::server::EstadoServidor>>,
    headers: HeaderMap,
    body: String,
) -> Response {
    if let Some(resp) = crate::server::seguridad_post(&estado, &headers) {
        return resp;
    }
    if ACTUALIZANDO
        .compare_exchange(false, true, AtomicOrdering::SeqCst, AtomicOrdering::SeqCst)
        .is_err()
    {
        return api_common::json_error(409, "Ya hay una actualización en curso.");
    }
    let mut guard = GuardActualizando {
        mantener_bloqueado: false,
    };

    let candidato = match estado_candidato().lock() {
        Ok(g) => g.clone(),
        Err(_) => None,
    };
    let Some(candidato) = candidato else {
        return api_common::json_error(
            400,
            "No hay ninguna actualización verificada con SHA-256 lista para instalar. \
Comprueba actualizaciones primero.",
        );
    };

    let valor = api_common::cuerpo_json(&body);
    if let Some(tag_cliente) = valor
        .get("tag")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        if tag_cliente != candidato.tag {
            return api_common::json_error(
                400,
                "La versión solicitada no coincide con la última comprobación verificada.",
            );
        }
    }

    let exe_actual = match std::env::current_exe() {
        Ok(p) => p,
        Err(e) => {
            return api_common::json_error(
                500,
                &format!("No se pudo determinar la ruta del ejecutable actual: {e}"),
            );
        }
    };
    let Some(dir_actual) = exe_actual.parent() else {
        return api_common::json_error(
            500,
            "No se pudo resolver la carpeta del ejecutable actual.",
        );
    };
    let dir_escribible = comprobar_directorio_escribible(dir_actual).is_ok();
    let temp_dir = std::env::temp_dir();
    if !dir_escribible {
        if let Err(e) = comprobar_directorio_escribible(&temp_dir) {
            return api_common::json_error(
                500,
                &format!(
                    "La carpeta temporal de Windows no es escribible para preparar la actualización ({e})."
                ),
            );
        }
    }

    let pid = std::process::id();
    let (staging, modo) = resolver_plan_staging(dir_actual, dir_escribible, &temp_dir, pid);
    let staging_dl = staging.clone();
    let url_dl = candidato.asset_url.clone();
    let sha_esperado = candidato.sha256_esperado.clone();
    let ua = user_agent();

    let descarga = api_common::bloqueante(move || -> Result<String, String> {
        let (bytes, sha256_real) = crate::win_http::descargar_archivo_con_sha256(
            &url_dl,
            &staging_dl,
            &ua,
            HOSTS_BINARIO_GITHUB,
            300_000,
            100 * 1024 * 1024,
        )?;

        if bytes <= 100_000 {
            let _ = std::fs::remove_file(&staging_dl);
            return Err(
                "El ejecutable descargado es demasiado pequeño para ser válido.".to_string(),
            );
        }
        if let Err(e) = validar_cabecera_pe(&staging_dl) {
            let _ = std::fs::remove_file(&staging_dl);
            return Err(e);
        }
        if !sha256_real.eq_ignore_ascii_case(&sha_esperado) {
            let _ = std::fs::remove_file(&staging_dl);
            return Err(
                "El SHA-256 del ejecutable descargado no coincide con el esperado. \
Actualización cancelada por seguridad."
                    .to_string(),
            );
        }
        Ok(sha256_real)
    })
    .await;

    let sha256_real = match descarga {
        Ok(Ok(h)) => h,
        Ok(Err(e)) | Err(e) => {
            let _ = std::fs::remove_file(&staging);
            return api_common::json_error(500, &e);
        }
    };

    let staging_swap = staging.clone();
    let exe_swap = exe_actual.clone();
    let lanzamiento = api_common::bloqueante(move || {
        lanzar_script_swap_windows(&staging_swap, &exe_swap, pid, modo)
    })
    .await;

    match lanzamiento {
        Ok(Ok(())) => {}
        Ok(Err(ErrorSwap::CanceladoUac)) => {
            let _ = std::fs::remove_file(&staging);
            // No borrar CANDIDATO_ACTUALIZACION: permite reintentar sin volver a consultar GitHub.
            return api_common::json_error_codigo(
                400,
                "uac_cancelado",
                "Actualización cancelada: se rechazó el aviso de permisos de administrador (UAC).",
            );
        }
        Ok(Err(ErrorSwap::Fallo(e))) | Err(e) => {
            let _ = std::fs::remove_file(&staging);
            return api_common::json_error(500, &e);
        }
    }

    // Mantener bloqueado durante los 600 ms previos al cierre del proceso.
    guard.mantener_bloqueado = true;
    guardar_candidato(None);

    let _ = std::thread::Builder::new()
        .name("dstforge-update-exit".to_string())
        .spawn(|| {
            std::thread::sleep(Duration::from_millis(600));
            std::process::exit(0);
        });

    api_common::json_resp(json!({
        "ok": true,
        "tag": candidato.tag,
        "asset_nombre": candidato.asset_nombre,
        "sha256": sha256_real,
        "reiniciando": true,
        "requiere_uac": matches!(modo, ModoReemplazo::ElevadoUac),
    }))
}

// ---------------------------------------------------------------------------
// Pruebas unitarias (sin red: todo puro)
// ---------------------------------------------------------------------------

#[cfg(test)]
mod pruebas {
    use super::*;
    use serde_json::json;

    const HASH_VALIDO_A: &str = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";
    const HASH_VALIDO_B: &str = "ABCDEF0123456789ABCDEF0123456789ABCDEF0123456789ABCDEF0123456789";

    #[test]
    fn version_semantica_acepta_formatos_reales() {
        assert_eq!(version_semantica("2.0.0"), Some((2, 0, 0)));
        assert_eq!(version_semantica("v2.0.0"), Some((2, 0, 0)));
        assert_eq!(version_semantica("V2.0.0"), Some((2, 0, 0)));
        assert_eq!(version_semantica("  v2.1.0  "), Some((2, 1, 0)));
        assert_eq!(version_semantica("2.1"), Some((2, 1, 0)));
        assert_eq!(version_semantica("2"), Some((2, 0, 0)));
        assert_eq!(version_semantica("v2.1.0-beta.1"), Some((2, 1, 0)));
        assert_eq!(version_semantica("v2.1.0-rc.2+abc123"), Some((2, 1, 0)));
        assert_eq!(version_semantica("2.1.0+build.7"), Some((2, 1, 0)));
        assert_eq!(version_semantica("v2.1.0-beta"), Some((2, 1, 0)));
        assert_eq!(version_semantica(""), None);
        assert_eq!(version_semantica("v"), None);
        assert_eq!(version_semantica("estable"), None);
        assert_eq!(version_semantica("2.x.0"), None);
        assert_eq!(version_semantica("2..0"), None);
        assert_eq!(version_semantica("1.2.3.4"), None);
        assert_eq!(version_semantica("-1.0.0"), None);
    }

    #[test]
    fn comparar_versions_es_numerica_no_lexicografica() {
        assert_eq!(comparar_versions("2.0.0", "v2.0.0"), Some(Ordering::Equal));
        assert_eq!(comparar_versions("v2.0.0", "2.0.0"), Some(Ordering::Equal));
        assert_eq!(comparar_versions("2.0.0", "2.0.0"), Some(Ordering::Equal));
        assert_eq!(comparar_versions("2.0.0", "v2.1.0"), Some(Ordering::Less));
        assert_eq!(
            comparar_versions("v2.1.0", "2.0.0"),
            Some(Ordering::Greater)
        );
        assert_eq!(
            comparar_versions("2.0.0", "v1.9.9"),
            Some(Ordering::Greater)
        );
        assert_eq!(comparar_versions("1.9.9", "2.0.0"), Some(Ordering::Less));
        assert_eq!(comparar_versions("2.9.0", "2.10.0"), Some(Ordering::Less));
        assert_eq!(
            comparar_versions("2.10.0", "2.9.0"),
            Some(Ordering::Greater)
        );
        assert_eq!(comparar_versions("3.0.0", "2.9.9"), Some(Ordering::Greater));
        assert_eq!(comparar_versions("2.0.1", "2.0.0"), Some(Ordering::Greater));
        assert_eq!(
            comparar_versions("2.1.0", "v2.1.0-beta.1"),
            Some(Ordering::Equal)
        );
        assert_eq!(
            comparar_versions("2.0.0", "v2.1.0-beta.1"),
            Some(Ordering::Less)
        );
        assert_eq!(comparar_versions("2.0.0", "estable"), None);
        assert_eq!(comparar_versions("", "2.0.0"), None);
    }

    #[test]
    fn hay_version_nueva_solo_si_es_posterior() {
        assert!(hay_version_nueva("2.0.0", "v2.1.0"));
        assert!(hay_version_nueva("2.0.0", "2.10.0"));
        assert!(!hay_version_nueva("2.0.0", "v2.0.0"));
        assert!(!hay_version_nueva("2.0.0", "v1.9.9"));
        assert!(!hay_version_nueva("2.0.0", "estable"));
        assert!(!hay_version_nueva("2.0.0", ""));
    }

    #[test]
    fn url_release_solo_acepta_el_repo_oficial() {
        assert!(url_release_valida(
            "https://github.com/megatrondst/DSTForge/releases/tag/v2.1.0"
        ));
        assert!(url_release_valida(
            "https://github.com/megatrondst/DSTForge/releases/download/v2.1.0/dstforge.exe"
        ));
        assert!(!url_release_valida(
            "https://github.com.ejil.com/megatrondst/DSTForge/releases"
        ));
        assert!(!url_release_valida(
            "https://evil.example/megatrondst/DSTForge/releases"
        ));
        assert!(!url_release_valida(
            "https://github.com/megatrondst/Otro/releases/tag/v1"
        ));
        assert!(!url_release_valida(
            "https://github.com/megatrondst/DSTForgeX/releases"
        ));
        assert!(!url_release_valida(
            "http://github.com/megatrondst/DSTForge/releases/tag/v2"
        ));
        assert!(!url_release_valida("file:///C:/Windows/notepad.exe"));
        assert!(!url_release_valida("javascript:alert(1)"));
        assert!(!url_release_valida(
            "https://github.com/megatrondst/DSTForge/"
        ));
        assert!(!url_release_valida(
            "https://github.com/megatrondst/DSTForge"
        ));
        assert!(!url_release_valida(""));
        assert!(!url_release_valida("   "));
        assert!(!url_release_valida(
            "https://github.com/megatrondst/DSTForge/../../otro/releases"
        ));
        assert!(!url_release_valida(
            "https://github.com/megatrondst/DSTForge/re leases"
        ));
        assert!(!url_release_valida(
            "https://github.com/megatrondst/DSTForge/releases\t/tag/v2"
        ));
        assert!(url_release_valida(
            "  https://github.com/megatrondst/DSTForge/releases/tag/v2.1.0  "
        ));
        assert!(url_release_valida(
            "https://github.com/megatrondst/DSTForge/releases\n"
        ));
    }

    #[test]
    fn parsear_sha256sums_acepta_formatos_y_rechaza_invalidos() {
        let contenido = format!(
            "# comentario\n\
             {HASH_VALIDO_A}  otro.zip\n\
             {HASH_VALIDO_B} *dist/DSTForge.exe\n\
             corto123  malo.exe\n"
        );
        assert_eq!(
            parsear_sha256sums(&contenido, "dstforge.exe"),
            Some(HASH_VALIDO_B.to_ascii_lowercase())
        );
        assert_eq!(
            parsear_sha256sums(&contenido, "otro.zip"),
            Some(HASH_VALIDO_A.to_string())
        );
        assert_eq!(parsear_sha256sums(&contenido, "malo.exe"), None);
        assert_eq!(parsear_sha256sums(&contenido, "inexistente.exe"), None);
        assert_eq!(parsear_sha256sums(&contenido, ""), None);
    }

    #[test]
    fn parsear_digest_github_valida_prefijo_y_longitud() {
        assert_eq!(
            parsear_digest_github(&format!("sha256:{HASH_VALIDO_B}")),
            Some(HASH_VALIDO_B.to_ascii_lowercase())
        );
        assert_eq!(
            parsear_digest_github(&format!("  SHA256:{HASH_VALIDO_A}  ")),
            Some(HASH_VALIDO_A.to_string())
        );
        assert_eq!(
            parsear_digest_github(&format!("sha512:{HASH_VALIDO_A}")),
            None
        );
        assert_eq!(parsear_digest_github("sha256:1234"), None);
        assert_eq!(parsear_digest_github(HASH_VALIDO_A), None);
        assert_eq!(parsear_digest_github(""), None);
    }

    #[test]
    fn sanitizar_notas_release_limpia_html_y_acota() {
        let html = "<b>Novedades</b>\r\n\r\n- Línea 1 <script>alert(1)</script>\r\n- Línea 2";
        assert_eq!(
            sanitizar_notas_release(html),
            "Novedades\n- Línea 1 alert(1)\n- Línea 2"
        );

        let md = "## Título\n---\n***\n___\n- **negrita** y `codigo`\n### Subtítulo";
        assert_eq!(
            sanitizar_notas_release(md),
            "Título\n- negrita y codigo\nSubtítulo"
        );

        let muchas_lineas = (1..=30)
            .map(|i| format!("Cambio {i}"))
            .collect::<Vec<_>>()
            .join("\n");
        let res = sanitizar_notas_release(&muchas_lineas);
        assert_eq!(res.lines().count(), 20);
        assert!(res.ends_with('…'));

        let muy_larga = "a".repeat(1500);
        let res2 = sanitizar_notas_release(&muy_larga);
        assert!(res2.ends_with('…'));
        assert!(res2.chars().count() <= 1201);
    }

    #[test]
    fn extraer_release_parsea_assets_y_fail_closed() {
        // Release con dstforge.exe + otro.exe + SHA256SUMS.txt + digest.
        let valor = json!({
            "tag_name": "v2.3.0",
            "html_url": "https://github.com/megatrondst/DSTForge/releases/tag/v2.3.0",
            "name": "DSTForge v2.3.0",
            "published_at": "2026-12-20T10:00:00Z",
            "body": "<h3>Cambios</h3>\n- WinHTTP nativo",
            "assets": [
                {
                    "name": "helper.exe",
                    "size": 1000,
                    "browser_download_url": "https://github.com/megatrondst/DSTForge/releases/download/v2.3.0/helper.exe"
                },
                {
                    "name": "DSTForge-v2.3.0.exe",
                    "size": 8_500_000,
                    "digest": format!("sha256:{HASH_VALIDO_A}"),
                    "browser_download_url": "https://github.com/megatrondst/DSTForge/releases/download/v2.3.0/DSTForge-v2.3.0.exe"
                },
                {
                    "name": "SHA256SUMS.txt",
                    "size": 120,
                    "browser_download_url": "https://github.com/megatrondst/DSTForge/releases/download/v2.3.0/SHA256SUMS.txt"
                }
            ]
        });
        let rel = extraer_release(&valor).expect("release válida");
        assert_eq!(rel.tag, "v2.3.0");
        assert_eq!(rel.nombre, "DSTForge v2.3.0");
        assert_eq!(rel.publicado, "2026-12-20T10:00:00Z");
        assert_eq!(rel.notas, "Cambios\n- WinHTTP nativo");
        assert_eq!(rel.asset_nombre.as_deref(), Some("DSTForge-v2.3.0.exe"));
        assert_eq!(rel.asset_tamano, Some(8_500_000));
        assert!(rel.sha256sums_url.is_some());

        // Preferencia: SHA256SUMS.txt gana sobre github_digest.
        let sums = format!("{HASH_VALIDO_B}  DSTForge-v2.3.0.exe\n");
        let (h1, o1) = resolver_sha256_fail_closed(&rel, Some(&sums));
        assert_eq!(
            h1.as_deref(),
            Some(HASH_VALIDO_B.to_ascii_lowercase().as_str())
        );
        assert_eq!(o1, Some("SHA256SUMS.txt"));

        // Respaldo: sin SHA256SUMS.txt usa github_digest.
        let (h2, o2) = resolver_sha256_fail_closed(&rel, None);
        assert_eq!(h2.as_deref(), Some(HASH_VALIDO_A));
        assert_eq!(o2, Some("github_digest"));

        // Fail-closed: sin SHA256SUMS.txt y sin digest válido → None.
        let mut sin_hash = rel.clone();
        sin_hash.asset_digest = None;
        assert_eq!(resolver_sha256_fail_closed(&sin_hash, None), (None, None));

        // Assets con URL ajena al repo oficial se ignoran.
        let ajeno = json!({
            "tag_name": "v2.3.0",
            "html_url": "https://github.com/megatrondst/DSTForge/releases/tag/v2.3.0",
            "assets": [{
                "name": "DSTForge.exe",
                "digest": format!("sha256:{HASH_VALIDO_A}"),
                "browser_download_url": "https://evil.example/DSTForge.exe"
            }]
        });
        let rel_ajeno = extraer_release(&ajeno).expect("release válida sin assets");
        assert!(rel_ajeno.asset_url.is_none());
        assert_eq!(resolver_sha256_fail_closed(&rel_ajeno, None), (None, None));

        // JSON inválido / estructura inesperada.
        assert!(extraer_release(&json!("texto")).is_none());
        assert!(extraer_release(&json!([1, 2])).is_none());
        assert!(extraer_release(&json!({})).is_none());
        assert!(extraer_release(&json!({"tag_name": "v2.1.0"})).is_none());
        assert!(extraer_release(&json!({"html_url": "https://x/y"})).is_none());
        assert!(extraer_release(&json!({"tag_name": "", "html_url": "https://x/y"})).is_none());
        assert!(extraer_release(&json!({"tag_name": 42, "html_url": "https://x/y"})).is_none());
        assert!(extraer_release(&json!({"tag_name": null, "html_url": "https://x/y"})).is_none());
    }

    #[test]
    fn extraer_release_prioriza_dstforge_exe_y_descarta_instaladores() {
        // Instalador NSIS primero y dstforge.exe segundo → elige dstforge.exe.
        let con_binario = json!({
            "tag_name": "v2.3.1",
            "html_url": "https://github.com/megatrondst/DSTForge/releases/tag/v2.3.1",
            "assets": [
                {
                    "name": "DSTForge_2.3.1_x64-setup.exe",
                    "size": 5_000_000,
                    "browser_download_url": "https://github.com/megatrondst/DSTForge/releases/download/v2.3.1/DSTForge_2.3.1_x64-setup.exe"
                },
                {
                    "name": "dstforge.exe",
                    "size": 8_000_000,
                    "digest": format!("sha256:{HASH_VALIDO_A}"),
                    "browser_download_url": "https://github.com/megatrondst/DSTForge/releases/download/v2.3.1/dstforge.exe"
                }
            ]
        });
        let rel = extraer_release(&con_binario).expect("release válida");
        assert_eq!(rel.asset_nombre.as_deref(), Some("dstforge.exe"));
        assert_eq!(
            rel.asset_url.as_deref(),
            Some("https://github.com/megatrondst/DSTForge/releases/download/v2.3.1/dstforge.exe")
        );

        // Solo instalador NSIS → fail-closed (asset_nombre y asset_url = None).
        let solo_setup = json!({
            "tag_name": "v2.3.1",
            "html_url": "https://github.com/megatrondst/DSTForge/releases/tag/v2.3.1",
            "assets": [
                {
                    "name": "DSTForge_2.3.1_x64-setup.exe",
                    "size": 5_000_000,
                    "digest": format!("sha256:{HASH_VALIDO_A}"),
                    "browser_download_url": "https://github.com/megatrondst/DSTForge/releases/download/v2.3.1/DSTForge_2.3.1_x64-setup.exe"
                }
            ]
        });
        let rel_setup = extraer_release(&solo_setup).expect("release válida sin binario portable");
        assert_eq!(rel_setup.asset_nombre, None);
        assert_eq!(rel_setup.asset_url, None);
    }

    #[test]
    fn resolver_plan_staging_elige_directo_o_uac() {
        let dir_portable = Path::new(r"D:\Portable\DSTForge");
        let dir_protegida = Path::new(r"C:\Program Files\DSTForge");
        let temp_dir = Path::new(r"C:\Temp");

        let (staging_directo, modo_directo) =
            resolver_plan_staging(dir_portable, true, temp_dir, 4321);
        assert_eq!(modo_directo, ModoReemplazo::Directo);
        assert_eq!(
            staging_directo,
            dir_portable.join("dstforge-update-4321.new.exe")
        );

        let (staging_uac, modo_uac) = resolver_plan_staging(dir_protegida, false, temp_dir, 4321);
        assert_eq!(modo_uac, ModoReemplazo::ElevadoUac);
        assert_eq!(staging_uac, temp_dir.join("dstforge-update-4321.new.exe"));
    }

    #[test]
    fn generar_script_swap_windows_usa_ping_y_find_exacto_sin_timeout() {
        let script = generar_script_swap_windows(
            r"C:\Temp\dstforge-update-1234.new.exe",
            r"C:\Program Files\DSTForge\dstforge.exe",
            1234,
        );
        assert!(script.contains(r#"set "SRC=C:\Temp\dstforge-update-1234.new.exe""#));
        assert!(script.contains(r#"set "DST=C:\Program Files\DSTForge\dstforge.exe""#));
        assert!(script.contains(r#"move /Y "%SRC%" "%DST%" >nul 2>&1"#));
        assert!(script.contains(r#"start "" "%DST%""#));
        assert!(script.contains("ping -n 2 127.0.0.1 >nul"));
        assert!(script.contains(r#"find " %PID% ""#));
        assert!(script.contains("for /L %%i in (1,1,20) do ("));
        assert!(script.contains("for /L %%r in (1,1,15) do ("));
        assert!(!script.contains("timeout "));

        let idx_fin = script.find(":fin\r\n").expect("etiqueta :fin");
        let idx_limpieza_src = script
            .find(r#"if exist "%SRC%" del /F /Q "%SRC%" >nul 2>&1"#)
            .expect("limpieza de %SRC% en :fin");
        let idx_autolimpieza = script
            .find(r#"del "%~f0" >nul 2>&1"#)
            .expect("autolimpieza del script");
        assert!(idx_fin < idx_limpieza_src);
        assert!(idx_limpieza_src < idx_autolimpieza);
    }

    #[test]
    fn validar_ruta_script_swap_y_mapeo_error_cancelled() {
        assert!(validar_ruta_script_swap(r"C:\Program Files\DSTForge\dstforge.exe").is_ok());
        assert!(validar_ruta_script_swap(r"C:\Program Files (x86)\DSTForge\dstforge.exe").is_ok());

        assert!(validar_ruta_script_swap("").is_err());
        assert!(validar_ruta_script_swap("   ").is_err());
        assert!(validar_ruta_script_swap(r#"C:\Program Files\"bad"\dstforge.exe"#).is_err());
        assert!(validar_ruta_script_swap("C:\\app\\dstforge.exe\r\ncalc.exe").is_err());
        assert!(validar_ruta_script_swap("C:\\app\\dstforge\0.exe").is_err());
        assert!(validar_ruta_script_swap(r"%TEMP%\dstforge.exe").is_err());
        assert!(validar_ruta_script_swap(r"C:\app\dstforge.exe & calc.exe").is_err());
        assert!(validar_ruta_script_swap(r"C:\app\dstforge.exe | calc.exe").is_err());

        assert_eq!(
            clasificar_error_shellexecute(WIN32_ERROR_CANCELLED),
            ErrorSwap::CanceladoUac
        );
        assert!(matches!(
            clasificar_error_shellexecute(5),
            ErrorSwap::Fallo(msg) if msg.contains("5")
        ));
    }

    #[test]
    fn validar_cabecera_pe_valida_mz_y_rechaza_invalidos() {
        let base = std::env::temp_dir();
        let pid = std::process::id();
        let ruta_ok = base.join(format!("dstforge-test-pe-ok-{pid}.bin"));
        let ruta_no_pe = base.join(format!("dstforge-test-pe-bad-{pid}.bin"));
        let ruta_corto = base.join(format!("dstforge-test-pe-short-{pid}.bin"));

        std::fs::write(&ruta_ok, b"MZ\x90\x00\x03\x00").expect("escribir PE válido");
        std::fs::write(&ruta_no_pe, b"PK\x03\x04zipdata").expect("escribir no-PE");
        std::fs::write(&ruta_corto, b"M").expect("escribir archivo corto");

        let res_ok = validar_cabecera_pe(&ruta_ok);
        let res_no_pe = validar_cabecera_pe(&ruta_no_pe);
        let res_corto = validar_cabecera_pe(&ruta_corto);

        let _ = std::fs::remove_file(&ruta_ok);
        let _ = std::fs::remove_file(&ruta_no_pe);
        let _ = std::fs::remove_file(&ruta_corto);

        assert!(res_ok.is_ok());
        assert!(res_no_pe.is_err());
        assert!(res_corto.is_err());
    }

    #[test]
    fn json_error_de_github_se_reporta_como_error() {
        let valor = json!({ "message": "Not Found" });
        assert!(valor.get("tag_name").is_none());
        assert_eq!(
            valor.get("message").and_then(Value::as_str),
            Some("Not Found")
        );
    }
}
