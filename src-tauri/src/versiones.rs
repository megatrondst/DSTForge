//! DSTForge v2.5 — comprobación MANUAL y opcional de nuevas versiones en
//! GitHub Releases.
//!
//!   * `POST /api/app/comprobar_actualizacion` → consulta GitHub y compara
//!   * `POST /api/app/abrir_release`           → abre la release validada
//!
//! La promesa de DSTForge es ser **100% offline por defecto**: este módulo NUNCA
//! se ejecuta al arrancar ni en segundo plano. Sólo corre cuando el usuario
//! pulsa «Comprobar actualizaciones» en Ajustes → «Acerca de y actualizaciones».
//!
//! Sin dependencias nuevas en `Cargo.toml`: la consulta se hace con
//! `api_common::ejecutar_con_sondeo` sobre `curl.exe` (`--max-time 10`), y si
//! curl no está disponible o vence su timeout se reintenta UNA vez con
//! PowerShell `Invoke-RestMethod` (`-TimeoutSec 12`). El header
//! `User-Agent: DSTForge/{versión}` es obligatorio en la API de GitHub.
//!
//! Las tres piezas duras (comparación semver, allowlist de URL y parseo del
//! JSON) son funciones PURAS, testeables sin red.

use std::cmp::Ordering;
use std::time::Duration;

use axum::extract::State;
use axum::http::HeaderMap;
use axum::response::Response;
use serde_json::{json, Value};

use crate::api_common;

/// API de Releases de GitHub para ESTE repositorio (siempre `latest`).
pub const URL_API: &str = "https://api.github.com/repos/megatrondst/DSTForge/releases/latest";

/// Prefijo EXACTO que debe tener la `html_url` devuelta por GitHub para que se
/// acepte (ni `http://`, ni otro host, ni otro repositorio con prefijo común).
pub const PREFIJO_RELEASE: &str = "https://github.com/megatrondst/DSTForge/";

/// Timeout del proceso `curl.exe` (coincide con su `--max-time`).
const TIMEOUT_CURL: Duration = Duration::from_secs(12);
/// Timeout del sondeo de PowerShell (él mismo usa `-TimeoutSec 12`).
const TIMEOUT_PS: Duration = Duration::from_secs(14);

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
}

// ---------------------------------------------------------------------------
// Comparación de versiones (función pura)
// ---------------------------------------------------------------------------

/// Extrae el triple semver `(major, minor, patch)` de una cadena de versión.
///
/// Tolera el formato real de los tags de GitHub:
/// - prefixo `v`/`V` opcional (`"v2.1.0"` → `(2,1,0)`);
/// - espacios alrededor (`" 2.1.0 "`);
/// - sufijo de prerelease o de build (`"2.1.0-beta.1"`, `"2.1.0+build.7"`,
///   `"v2.1.0-rc.2+abc"`): se ignora el sufijo y se compara el núcleo;
/// - componentes ausentes (`"2.1"` → `(2,1,0)`).
///
/// `None` si no hay al menos un componente numérico o alguno no lo es
/// (`"estable"`, `"2.x.0"`, `""`, `"v"`). La prerelease se considera IGUAL que
/// su núcleo a propósito: `v2.1.0-beta.1` no debe parecer «antigua» frente a
/// una release final `v2.1.0` ni viceversa.
pub fn version_semantica(texto: &str) -> Option<(u64, u64, u64)> {
    let limpio = texto.trim();
    let limpio = limpio.strip_prefix(['v', 'V']).unwrap_or(limpio);
    let limpio = limpio.trim();
    if limpio.is_empty() {
        return None;
    }
    // Núcleo: hasta el primer '-' (prerelease) o '+' (build metadata).
    let corte = limpio
        .find(['-', '+'])
        .unwrap_or(limpio.len());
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

/// Compara dos versiones en formato semver (acepta prefixo `v` y sufijos).
///
/// `Some(Ordering::Less)` si `a` es anterior a `b`, `Greater` si es posterior y
/// `Equal` si son la misma versión. `None` si alguna de las dos no se puede
/// parsear (el llamador decide cómo reportarlo). La comparación es NUMÉRICA
/// componente a componente: `2.10.0` es posterior a `2.9.0` (un orden
/// lexicográfico ingenuo lo daría al revés).
pub fn comparar_versions(a: &str, b: &str) -> Option<Ordering> {
    let (ma, mi, pa) = version_semantica(a)?;
    let (mb, mi2, pb) = version_semantica(b)?;
    Some((ma, mi, pa).cmp(&(mb, mi2, pb)))
}

/// ¿El tag de la release representa una versión POSTERIOR a `actual`?
/// Compara `comparar_versions(actual, tag)`: `Less` significa que la installed
/// (`actual`) es anterior al tag → hay versión nueva. `false` si cualquiera de
/// las dos no se parsea (ante la duda: «al día»).
pub fn hay_version_nueva(actual: &str, tag: &str) -> bool {
    matches!(comparar_versions(actual, tag), Some(Ordering::Less))
}

// ---------------------------------------------------------------------------
// Allowlist de la URL del release (función pura)
// ---------------------------------------------------------------------------

/// `true` sólo si `url` es EXACTAMENTE un release de
/// `https://github.com/megatrondst/DSTForge/…`:
/// - esquema `https://` (nada de `http://`, `file://`, `javascript:`…);
/// - host `github.com` (se rechaza `github.com.ejil.com` y parecidos);
/// - ruta que empieza por `/megatrondst/DSTForge/` (se rechaza
///   `…/DSTForgeX/…` y el repo a secas, que no es un release);
/// - sin espacios, controles ni segmentos `..` (nada de `/../..` ni saltos al
///   home de GitHub por engaños de ruta).
pub fn url_release_valida(url: &str) -> bool {
    let url = url.trim();
    let resto = match url.strip_prefix(PREFIJO_RELEASE) {
        Some(r) => r,
        None => return false,
    };
    if resto.is_empty() {
        return false; // https://github.com/megatrondst/DSTForge/ (el repo, no un release)
    }
    if resto.chars().any(|c| c.is_whitespace() || c.is_control()) {
        return false;
    }
    if resto.split('/').any(|segmento| segmento == "..") {
        return false;
    }
    true
}

// ---------------------------------------------------------------------------
// Parseo del JSON de GitHub (función pura)
// ---------------------------------------------------------------------------

/// Extrae la release del JSON de `/releases/latest`. `None` si falta
/// `tag_name`/`html_url` o no son cadenas no vacías. El `name` ausente se
/// sustituye por el propio tag y `published_at` ausente queda vacío.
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
    Some(ReleaseInfo {
        tag: tag.to_string(),
        url: url.to_string(),
        nombre,
        publicado,
    })
}

// ---------------------------------------------------------------------------
// Consulta de red (curl.exe → PowerShell)
// ---------------------------------------------------------------------------

/// User-Agent obligatorio para la API de GitHub: `DSTForge/{versión}`.
fn user_agent() -> String {
    format!("DSTForge/{}", crate::config::APP_VERSION)
}

/// `curl.exe --silent --show-error --location --max-time 10 -H User-Agent…`.
/// Devuelve el stdout crudo; `None` si curl no existe, vence el timeout o
/// termina con código ≠ 0 (en ese caso el llamador prueba PowerShell).
fn consultar_curl(url: &str, ua: &str) -> Option<String> {
    use std::process::Command;

    let mut cmd = Command::new("curl.exe");
    cmd.args([
        "--silent",
        "--show-error",
        "--location",
        "--max-time",
        "10",
        "--header",
        &format!("User-Agent: {ua}"),
        "--header",
        "Accept: application/vnd.github+json",
        url,
    ]);
    let salida = api_common::ejecutar_con_sondeo(&mut cmd, TIMEOUT_CURL, None);
    if salida.fallo.is_some() || salida.agotado || salida.codigo != 0 {
        return None;
    }
    let texto = salida.stdout.trim();
    if texto.is_empty() {
        return None;
    }
    Some(texto.to_string())
}

/// Reintento con PowerShell `Invoke-RestMethod` (timeout acotado de 12 s),
/// para equipos sin `curl.exe` en el PATH. TLS 1.2 forzado: PowerShell 5.1 no
/// lo negocia por defecto en todos los equipos y la API de GitHub lo exige.
fn consultar_powershell(url: &str, ua: &str) -> Option<String> {
    let script = format!(
        "$ErrorActionPreference='Stop'; \
[Net.ServicePointManager]::SecurityProtocol=[Net.SecurityProtocolType]::Tls12; \
try {{ \
  $r = Invoke-RestMethod -Uri '{url}' -Headers @{{'User-Agent'='{ua}'}} -TimeoutSec 12; \
  $r | ConvertTo-Json -Depth 6 -Compress \
}} catch {{ Write-Error $_; exit 1 }}"
    );
    let mut cmd = std::process::Command::new("powershell.exe");
    cmd.args([
        "-NoProfile",
        "-NonInteractive",
        "-ExecutionPolicy",
        "Bypass",
        "-Command",
        &script,
    ]);
    let salida = api_common::ejecutar_con_sondeo(&mut cmd, TIMEOUT_PS, None);
    if salida.fallo.is_some() || salida.agotado || salida.codigo != 0 {
        return None;
    }
    let texto = salida.stdout.trim();
    if texto.is_empty() {
        return None;
    }
    Some(texto.to_string())
}

/// Pide la release más reciente y la normaliza. Errores con mensaje legible
/// (el handler los traduce a `{ok:false, error, codigo}` con HTTP 200, nunca 5xx).
pub fn obtener_release() -> Result<ReleaseInfo, String> {
    let ua = user_agent();
    let texto = consultar_curl(URL_API, &ua)
        .or_else(|| consultar_powershell(URL_API, &ua))
        .ok_or_else(|| {
            "No se pudo consultar GitHub (sin curl.exe ni respuesta de PowerShell). \
No hay conexión o GitHub no respondió a tiempo.".to_string()
        })?;

    let valor: Value = serde_json::from_str(&texto).map_err(|_| {
        "GitHub devolvió una respuesta que no es JSON (posible límite de peticiones o proxy).".to_string()
    })?;

    // Errores conocidos de la API: {message: "…"} sin tag_name.
    if valor.get("tag_name").is_none() {
        let mensaje = valor
            .get("message")
            .and_then(Value::as_str)
            .unwrap_or("GitHub no devolvió ninguna release");
        return Err(mensaje.to_string());
    }

    extraer_release(&valor).ok_or_else(|| {
        "La release de GitHub no trae tag_name/html_url válidos.".to_string()
    })
}

/// Versión «bonita» del tag (sin el prefixo `v`) para mostrar en la UI.
fn version_nueva(tag: &str) -> Value {
    let limpia = tag.trim().trim_start_matches(['v', 'V']);
    Value::String(limpia.to_string())
}

/// Comparación completa para el endpoint: versión actual, versión de la
/// release, si hay una nueva y la URL ya validada (`url: null` si es ajena).
/// Bloqueante (lanza procesos): el handler lo envuelve en `bloqueante`.
pub fn comprobar_actualizacion_value() -> Value {
    let actual = crate::config::APP_VERSION.to_string();
    match obtener_release() {
        Err(error) => json!({
            "ok": false,
            "codigo": "sin_red",
            "version_actual": actual,
            "error": error,
        }),
        Ok(release) => {
            let nueva = hay_version_nueva(&actual, &release.tag);
            let url_valida = url_release_valida(&release.url);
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
            })
        }
    }
}

// ---------------------------------------------------------------------------
// Handlers HTTP
// ---------------------------------------------------------------------------

/// `POST /api/app/comprobar_actualizacion` (cuerpo ignorado). Gate CSRF
/// `server::seguridad_post`; sólo se ejecuta cuando el usuario pulsa el botón.
/// La respuesta es SIEMPRE HTTP 200: los fallos de red viajan como
/// `{ok:false, error, codigo:"sin_red"}` (nunca 5xx, igual que
/// `/api/red/ip_publica`).
pub async fn api_comprobar_actualizacion(
    State(estado): State<std::sync::Arc<crate::server::EstadoServidor>>,
    headers: HeaderMap,
    _body: String,
) -> Response {
    if let Some(resp) = crate::server::seguridad_post(&estado, &headers) {
        return resp;
    }
    // Bloqueante (process::Command + sondeo): sale del runtime de tokio.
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
/// (ShellExecuteW) SÓLO si [`url_release_valida`] acepta la URL; cualquier otro
/// valor → 400 sin abrir nada.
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
    // `bloqueante` envuelve el Result de shell_abrir_url: se aplana para
    // distinguir «spawn falló» de «el shell rechazó la apertura».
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

// ---------------------------------------------------------------------------
// Pruebas unitarias (sin red: todo puro)
// ---------------------------------------------------------------------------

#[cfg(test)]
mod pruebas {
    use super::*;
    use serde_json::json;

    #[test]
    fn version_semantica_acepta_formatos_reales() {
        assert_eq!(version_semantica("2.0.0"), Some((2, 0, 0)));
        assert_eq!(version_semantica("v2.0.0"), Some((2, 0, 0)));
        assert_eq!(version_semantica("V2.0.0"), Some((2, 0, 0)));
        assert_eq!(version_semantica("  v2.1.0  "), Some((2, 1, 0)));
        // Componentes ausentes → relleno con ceros.
        assert_eq!(version_semantica("2.1"), Some((2, 1, 0)));
        assert_eq!(version_semantica("2"), Some((2, 0, 0)));
        // Sufijos ignorados (prerelease y build metadata).
        assert_eq!(version_semantica("v2.1.0-beta.1"), Some((2, 1, 0)));
        assert_eq!(version_semantica("v2.1.0-rc.2+abc123"), Some((2, 1, 0)));
        assert_eq!(version_semantica("2.1.0+build.7"), Some((2, 1, 0)));
        assert_eq!(version_semantica("v2.1.0-beta"), Some((2, 1, 0)));
        // Ilegibles → None (el llamador trata «al día» ante la duda).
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
        // Mismo número con o sin prefixo v: IGUAL.
        assert_eq!(comparar_versions("2.0.0", "v2.0.0"), Some(Ordering::Equal));
        assert_eq!(comparar_versions("v2.0.0", "2.0.0"), Some(Ordering::Equal));
        assert_eq!(comparar_versions("2.0.0", "2.0.0"), Some(Ordering::Equal));
        // Posterior / anterior.
        assert_eq!(comparar_versions("2.0.0", "v2.1.0"), Some(Ordering::Less));
        assert_eq!(comparar_versions("v2.1.0", "2.0.0"), Some(Ordering::Greater));
        assert_eq!(comparar_versions("2.0.0", "v1.9.9"), Some(Ordering::Greater));
        assert_eq!(comparar_versions("1.9.9", "2.0.0"), Some(Ordering::Less));
        // 2.10.0 > 2.9.0 (un orden alfabético ingenuo fallaría aquí).
        assert_eq!(comparar_versions("2.9.0", "2.10.0"), Some(Ordering::Less));
        assert_eq!(comparar_versions("2.10.0", "2.9.0"), Some(Ordering::Greater));
        // Major/minor/patch por separado.
        assert_eq!(comparar_versions("3.0.0", "2.9.9"), Some(Ordering::Greater));
        assert_eq!(comparar_versions("2.0.1", "2.0.0"), Some(Ordering::Greater));
        // Prerelease == su núcleo (no confunde «beta» con «antigua»).
        assert_eq!(comparar_versions("2.1.0", "v2.1.0-beta.1"), Some(Ordering::Equal));
        assert_eq!(comparar_versions("2.0.0", "v2.1.0-beta.1"), Some(Ordering::Less));
        // Ilegibles → None.
        assert_eq!(comparar_versions("2.0.0", "estable"), None);
        assert_eq!(comparar_versions("", "2.0.0"), None);
    }

    #[test]
    fn hay_version_nueva_solo_si_es_posterior() {
        assert!(hay_version_nueva("2.0.0", "v2.1.0"));
        assert!(hay_version_nueva("2.0.0", "2.10.0"));
        assert!(!hay_version_nueva("2.0.0", "v2.0.0"));
        assert!(!hay_version_nueva("2.0.0", "v1.9.9"));
        // Ante tag ilegible: NO se anuncia nada nuevo.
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
        // Host ajeno con prefijo casi idéntico.
        assert!(!url_release_valida("https://github.com.ejil.com/megatrondst/DSTForge/releases"));
        assert!(!url_release_valida("https://evil.example/megatrondst/DSTForge/releases"));
        // Otro repositorio.
        assert!(!url_release_valida("https://github.com/megatrondst/Otro/releases/tag/v1"));
        // Repositorio con nombre que EMPLEZA el nuestro.
        assert!(!url_release_valida("https://github.com/megatrondst/DSTForgeX/releases"));
        // Esquemas distintos de HTTPS.
        assert!(!url_release_valida("http://github.com/megatrondst/DSTForge/releases/tag/v2"));
        assert!(!url_release_valida("file:///C:/Windows/notepad.exe"));
        assert!(!url_release_valida("javascript:alert(1)"));
        // El repo a secas (sin release) y basura.
        assert!(!url_release_valida("https://github.com/megatrondst/DSTForge/"));
        assert!(!url_release_valida("https://github.com/megatrondst/DSTForge"));
        assert!(!url_release_valida(""));
        assert!(!url_release_valida("   "));
        // Saltos de segmento.
        assert!(!url_release_valida(
            "https://github.com/megatrondst/DSTForge/../../otro/releases"
        ));
        // Espacios/controles INTERNOS: rechazados.
        assert!(!url_release_valida("https://github.com/megatrondst/DSTForge/re leases"));
        assert!(!url_release_valida("https://github.com/megatrondst/DSTForge/releases\t/tag/v2"));
        // Espacios en los extremos: tolerados (se recortan, como en un navegador).
        assert!(url_release_valida(
            "  https://github.com/megatrondst/DSTForge/releases/tag/v2.1.0  "
        ));
        assert!(url_release_valida("https://github.com/megatrondst/DSTForge/releases\n"));
    }

    #[test]
    fn extraer_release_parsea_y_rechaza() {
        // Release completa.
        let valor = json!({
            "tag_name": "v2.1.0",
            "html_url": "https://github.com/megatrondst/DSTForge/releases/tag/v2.1.0",
            "name": "DSTForge v2.1.0",
            "published_at": "2026-12-20T10:00:00Z"
        });
        let rel = extraer_release(&valor).expect("release válida");
        assert_eq!(rel.tag, "v2.1.0");
        assert_eq!(rel.nombre, "DSTForge v2.1.0");
        assert_eq!(rel.publicado, "2026-12-20T10:00:00Z");
        assert!(url_release_valida(&rel.url));

        // Sin name/published_at → nombre = tag y publicado vacío.
        let sin_nombre = json!({
            "tag_name": "v2.1.0",
            "html_url": "https://github.com/megatrondst/DSTForge/releases/tag/v2.1.0"
        });
        let rel = extraer_release(&sin_nombre).expect("release sin name");
        assert_eq!(rel.nombre, "v2.1.0");
        assert_eq!(rel.publicado, "");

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
    fn json_error_de_github_se_reporta_como_error() {
        // {message: …} sin tag_name (rate limit, repo privado, 404).
        let valor = json!({ "message": "Not Found" });
        assert!(valor.get("tag_name").is_none());
        assert_eq!(
            valor.get("message").and_then(Value::as_str),
            Some("Not Found")
        );
    }
}