//! Cliente HTTPS nativo vía WinHTTP (`windows::Win32::Networking::WinHttp`).
//!
//! 100 % offline por defecto: este módulo solo se invoca ante acción explícita
//! del usuario (comprobación/actualización de versiones, descarga de AMDNR o
//! consulta manual de IP pública).
//!
//! Garantías de seguridad:
//! - Solo esquema `https://` estricto (rechaza `http://`, `file://`, `user@host`,
//!   espacios/controles, puertos inválidos y segmentos `..`).
//! - Allowlist exacta (case-insensitive) de hosts permitidos.
//! - Redirects automáticos desactivados (`WINHTTP_DISABLE_REDIRECTS`); los
//!   saltos `301/302/303/307/308` se siguen manualmente (máx. 4) revalidando
//!   `Location` contra `parsear_url_https` y `hosts_permitidos`.
//! - Cierre determinista de handles con guard RAII (`WinHttpHandle`).
//! - Descargas en streaming con límite estricto de bytes y cálculo SHA-256
//!   simultáneo (borrando el archivo temporal ante cualquier error).

use std::path::Path;

/// Máximo de redirecciones manuales permitidas por petición.
#[cfg(windows)]
const MAX_REDIRECTS: usize = 4;

/// URL HTTPS ya validada y descompuesta para WinHTTP.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UrlHttps {
    pub host: String,
    pub puerto: u16,
    pub ruta_y_query: String,
}

// ---------------------------------------------------------------------------
// Parser / validador puro de URLs HTTPS (compila y se testea sin red)
// ---------------------------------------------------------------------------

/// Parsea y valida una URL `https://` estricta contra una allowlist de hosts.
///
/// Rechaza:
/// - cualquier esquema distinto de `https://` (incluidos `http://`, `file://`, etc.);
/// - espacios o caracteres de control;
/// - credenciales en la autoridad (`user@host`);
/// - puertos vacíos, cero o fuera de rango `1..=65535`;
/// - segmentos `..` (o `%2e%2e`) y barras invertidas en la ruta;
/// - hosts que no coincidan exactamente (case-insensitive) con `hosts_permitidos`.
pub fn parsear_url_https(url: &str, hosts_permitidos: &[&str]) -> Result<UrlHttps, String> {
    if url.is_empty() {
        return Err("URL vacía".to_string());
    }
    if url.chars().any(|c| c.is_whitespace() || c.is_control()) {
        return Err("La URL contiene espacios o caracteres de control".to_string());
    }

    let resto = url
        .strip_prefix("https://")
        .ok_or_else(|| "Solo se permiten URLs con esquema https://".to_string())?;
    if resto.is_empty() {
        return Err("URL sin host".to_string());
    }

    let corte = resto.find(['/', '?', '#']).unwrap_or(resto.len());
    let autoridad = &resto[..corte];
    let cola_con_frag = &resto[corte..];
    // El fragmento `#...` no se envía por HTTP.
    let cola = cola_con_frag.split('#').next().unwrap_or("");

    if autoridad.is_empty() {
        return Err("URL sin host".to_string());
    }
    if autoridad.contains('@') {
        return Err("No se permiten credenciales en la URL".to_string());
    }
    if autoridad.contains('\\') {
        return Err("Autoridad de URL inválida".to_string());
    }

    let (host, puerto) = if let Some((h, p_str)) = autoridad.split_once(':') {
        if p_str.is_empty() || p_str.contains(':') {
            return Err("Puerto inválido en la URL".to_string());
        }
        let puerto: u16 = p_str
            .parse()
            .map_err(|_| "Puerto inválido en la URL".to_string())?;
        if puerto == 0 {
            return Err("Puerto inválido en la URL".to_string());
        }
        (h, puerto)
    } else {
        (autoridad, 443u16)
    };

    if host.is_empty()
        || host.starts_with('.')
        || host.ends_with('.')
        || host.starts_with('-')
        || host.ends_with('-')
        || host.contains("..")
        || !host
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '.' || c == '-')
    {
        return Err(format!("Host inválido en la URL: {host}"));
    }

    if !hosts_permitidos
        .iter()
        .any(|permitido| host.eq_ignore_ascii_case(permitido))
    {
        return Err(format!("Host fuera de la allowlist: {host}"));
    }

    let ruta_y_query = if cola.is_empty() {
        "/".to_string()
    } else if cola.starts_with('?') {
        format!("/{cola}")
    } else {
        cola.to_string()
    };

    let solo_ruta = ruta_y_query.split('?').next().unwrap_or(&ruta_y_query);
    if solo_ruta.contains('\\') {
        return Err("La ruta contiene barras invertidas no permitidas".to_string());
    }
    if solo_ruta
        .split('/')
        .any(|seg| seg == ".." || seg.eq_ignore_ascii_case("%2e%2e"))
    {
        return Err("La ruta contiene segmentos '..' no permitidos".to_string());
    }

    Ok(UrlHttps {
        host: host.to_ascii_lowercase(),
        puerto,
        ruta_y_query,
    })
}

/// Resuelve un header HTTP `Location` (absoluto, scheme-relative o relativo)
/// respecto a la URL actual. El resultado debe volver a pasar por
/// [`parsear_url_https`] antes de seguir el salto.
pub(crate) fn resolver_location(actual: &UrlHttps, location: &str) -> Result<String, String> {
    let loc = location.trim();
    if loc.is_empty() {
        return Err("Redirección con header Location vacío".to_string());
    }
    if loc.chars().any(|c| c.is_whitespace() || c.is_control()) {
        return Err("Redirección con header Location inválido".to_string());
    }

    if loc.contains("://") {
        return Ok(loc.to_string());
    }
    if loc.starts_with("//") {
        return Ok(format!("https:{loc}"));
    }

    let sufijo_puerto = if actual.puerto == 443 {
        String::new()
    } else {
        format!(":{}", actual.puerto)
    };

    if loc.starts_with('/') {
        return Ok(format!("https://{}{}{}", actual.host, sufijo_puerto, loc));
    }

    let ruta_base = actual.ruta_y_query.split('?').next().unwrap_or("/");
    if loc.starts_with('?') {
        return Ok(format!(
            "https://{}{}{}{}",
            actual.host, sufijo_puerto, ruta_base, loc
        ));
    }

    let dir = match ruta_base.rfind('/') {
        Some(idx) => &ruta_base[..=idx],
        None => "/",
    };
    Ok(format!(
        "https://{}{}{}{}",
        actual.host, sufijo_puerto, dir, loc
    ))
}

// ---------------------------------------------------------------------------
// Implementación nativa Windows (WinHTTP)
// ---------------------------------------------------------------------------

#[cfg(windows)]
mod imp {
    use super::{parsear_url_https, resolver_location, UrlHttps, MAX_REDIRECTS};
    use sha2::{Digest, Sha256};
    use std::ffi::c_void;
    use std::fs::File;
    use std::io::Write;
    use std::path::Path;
    use windows::core::PCWSTR;
    use windows::Win32::Foundation::GetLastError;
    use windows::Win32::Networking::WinHttp::{
        WinHttpAddRequestHeaders, WinHttpCloseHandle, WinHttpConnect, WinHttpOpen,
        WinHttpOpenRequest, WinHttpQueryDataAvailable, WinHttpQueryHeaders, WinHttpReadData,
        WinHttpReceiveResponse, WinHttpSendRequest, WinHttpSetOption, WinHttpSetTimeouts,
        WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY, WINHTTP_ADDREQ_FLAG_ADD, WINHTTP_ADDREQ_FLAG_REPLACE,
        WINHTTP_DISABLE_REDIRECTS, WINHTTP_FLAG_SECURE, WINHTTP_OPTION_DISABLE_FEATURE,
        WINHTTP_QUERY_FLAG_NUMBER, WINHTTP_QUERY_LOCATION, WINHTTP_QUERY_STATUS_CODE,
    };

    /// Guard RAII sobre un handle `HINTERNET` de WinHTTP.
    struct WinHttpHandle(*mut c_void);

    impl WinHttpHandle {
        fn new(raw: *mut c_void, contexto: &str) -> Result<Self, String> {
            if raw.is_null() {
                let err = unsafe { GetLastError().0 };
                return Err(format!("WinHTTP {contexto} falló (código {err})"));
            }
            Ok(Self(raw))
        }

        fn raw(&self) -> *mut c_void {
            self.0
        }
    }

    impl Drop for WinHttpHandle {
        fn drop(&mut self) {
            if !self.0.is_null() {
                unsafe {
                    let _ = WinHttpCloseHandle(self.0);
                }
                self.0 = std::ptr::null_mut();
            }
        }
    }

    fn a_wide(s: &str) -> Vec<u16> {
        s.encode_utf16().chain(std::iter::once(0)).collect()
    }

    fn es_redirect(status: u32) -> bool {
        matches!(status, 301 | 302 | 303 | 307 | 308)
    }

    fn consultar_status(hrequest: &WinHttpHandle) -> Result<u32, String> {
        let mut status: u32 = 0;
        let mut tam: u32 = std::mem::size_of::<u32>() as u32;
        unsafe {
            WinHttpQueryHeaders(
                hrequest.raw(),
                WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER,
                PCWSTR::null(),
                Some(&mut status as *mut u32 as *mut c_void),
                &mut tam,
                std::ptr::null_mut(),
            )
        }
        .map_err(|e| format!("No se pudo leer el código HTTP: {e}"))?;
        Ok(status)
    }

    fn consultar_location(hrequest: &WinHttpHandle) -> Result<String, String> {
        let mut tam: u32 = 0;
        let _ = unsafe {
            WinHttpQueryHeaders(
                hrequest.raw(),
                WINHTTP_QUERY_LOCATION,
                PCWSTR::null(),
                None,
                &mut tam,
                std::ptr::null_mut(),
            )
        };
        if tam == 0 {
            return Err("Redirección sin header Location".to_string());
        }
        let n_u16 = (tam as usize).div_ceil(2) + 1;
        let mut buf = vec![0u16; n_u16];
        let mut tam_real = (buf.len() * 2) as u32;
        unsafe {
            WinHttpQueryHeaders(
                hrequest.raw(),
                WINHTTP_QUERY_LOCATION,
                PCWSTR::null(),
                Some(buf.as_mut_ptr() as *mut c_void),
                &mut tam_real,
                std::ptr::null_mut(),
            )
        }
        .map_err(|e| format!("No se pudo leer header Location: {e}"))?;
        let chars = (tam_real as usize) / 2;
        let slice = &buf[..chars.min(buf.len())];
        let limpio = slice
            .iter()
            .take_while(|&&c| c != 0)
            .copied()
            .collect::<Vec<_>>();
        Ok(String::from_utf16_lossy(&limpio))
    }

    /// Abre una sesión WinHTTP, sigue redirects seguros de forma manual (máx. 4)
    /// y entrega `(session, connect, request)` listo para leer el cuerpo de una
    /// respuesta `200..=299`.
    fn abrir_peticion_get(
        url_inicial: &str,
        user_agent: &str,
        accept: Option<&str>,
        hosts_permitidos: &[&str],
        timeout_ms: u32,
    ) -> Result<(WinHttpHandle, WinHttpHandle, WinHttpHandle), String> {
        let mut actual: UrlHttps = parsear_url_https(url_inicial, hosts_permitidos)?;

        let ua_w = a_wide(user_agent);
        let session = WinHttpHandle::new(
            unsafe {
                WinHttpOpen(
                    PCWSTR(ua_w.as_ptr()),
                    WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY,
                    PCWSTR::null(),
                    PCWSTR::null(),
                    0,
                )
            },
            "WinHttpOpen",
        )?;

        let to_i32 = timeout_ms.min(i32::MAX as u32) as i32;
        let resolve_ms = to_i32.min(15_000);
        let connect_ms = to_i32.min(20_000);
        unsafe { WinHttpSetTimeouts(session.raw(), resolve_ms, connect_ms, to_i32, to_i32) }
            .map_err(|e| format!("WinHttpSetTimeouts falló: {e}"))?;

        let verb_w = a_wide("GET");

        for salto in 0..=MAX_REDIRECTS {
            let host_w = a_wide(&actual.host);
            let connect = WinHttpHandle::new(
                unsafe { WinHttpConnect(session.raw(), PCWSTR(host_w.as_ptr()), actual.puerto, 0) },
                "WinHttpConnect",
            )?;

            let ruta_w = a_wide(&actual.ruta_y_query);
            let request = WinHttpHandle::new(
                unsafe {
                    WinHttpOpenRequest(
                        connect.raw(),
                        PCWSTR(verb_w.as_ptr()),
                        PCWSTR(ruta_w.as_ptr()),
                        PCWSTR::null(),
                        PCWSTR::null(),
                        std::ptr::null(),
                        WINHTTP_FLAG_SECURE,
                    )
                },
                "WinHttpOpenRequest",
            )?;

            // Desactivar redirects automáticos: cada salto se valida manualmente.
            let desactivar: u32 = WINHTTP_DISABLE_REDIRECTS;
            let bytes_opcion = desactivar.to_ne_bytes();
            unsafe {
                WinHttpSetOption(
                    Some(request.raw() as *const c_void),
                    WINHTTP_OPTION_DISABLE_FEATURE,
                    Some(&bytes_opcion),
                )
            }
            .map_err(|e| format!("No se pudo desactivar redirects automáticos: {e}"))?;

            if let Some(acc) = accept {
                let hdr = format!("Accept: {acc}\r\n");
                let hdr_w: Vec<u16> = hdr.encode_utf16().collect();
                unsafe {
                    WinHttpAddRequestHeaders(
                        request.raw(),
                        &hdr_w,
                        WINHTTP_ADDREQ_FLAG_ADD | WINHTTP_ADDREQ_FLAG_REPLACE,
                    )
                }
                .map_err(|e| format!("No se pudo añadir header Accept: {e}"))?;
            }

            unsafe { WinHttpSendRequest(request.raw(), None, None, 0, 0, 0) }
                .map_err(|e| format!("Error enviando petición HTTPS a {}: {e}", actual.host))?;

            unsafe { WinHttpReceiveResponse(request.raw(), std::ptr::null_mut()) }
                .map_err(|e| format!("Error recibiendo respuesta HTTPS de {}: {e}", actual.host))?;

            let status = consultar_status(&request)?;
            if es_redirect(status) {
                if salto == MAX_REDIRECTS {
                    return Err("Demasiadas redirecciones HTTPS (máximo 4)".to_string());
                }
                let loc = consultar_location(&request)?;
                let siguiente = resolver_location(&actual, &loc)?;
                actual = parsear_url_https(&siguiente, hosts_permitidos)?;
                continue;
            }

            if !(200..=299).contains(&status) {
                return Err(format!("HTTP {status}"));
            }

            return Ok((session, connect, request));
        }

        Err("Demasiadas redirecciones HTTPS".to_string())
    }

    pub fn get_texto(
        url: &str,
        user_agent: &str,
        accept: Option<&str>,
        hosts_permitidos: &[&str],
        timeout_ms: u32,
        max_bytes: usize,
    ) -> Result<String, String> {
        let (_session, _connect, request) =
            abrir_peticion_get(url, user_agent, accept, hosts_permitidos, timeout_ms)?;

        let mut acumulado: Vec<u8> = Vec::new();
        let mut chunk = vec![0u8; 16 * 1024];

        loop {
            let mut disponibles: u32 = 0;
            unsafe { WinHttpQueryDataAvailable(request.raw(), &mut disponibles) }
                .map_err(|e| format!("Error consultando datos HTTPS: {e}"))?;
            if disponibles == 0 {
                break;
            }
            let a_leer = (disponibles as usize).min(chunk.len()) as u32;
            let mut leidos: u32 = 0;
            unsafe {
                WinHttpReadData(
                    request.raw(),
                    chunk.as_mut_ptr() as *mut c_void,
                    a_leer,
                    &mut leidos,
                )
            }
            .map_err(|e| format!("Error leyendo respuesta HTTPS: {e}"))?;
            if leidos == 0 {
                break;
            }
            let nuevo_total = acumulado.len().saturating_add(leidos as usize);
            if nuevo_total > max_bytes {
                return Err(format!(
                    "La respuesta supera el límite permitido ({max_bytes} bytes)"
                ));
            }
            acumulado.extend_from_slice(&chunk[..leidos as usize]);
        }

        Ok(String::from_utf8_lossy(&acumulado).into_owned())
    }

    pub fn descargar_archivo_con_sha256(
        url: &str,
        destino: &Path,
        user_agent: &str,
        hosts_permitidos: &[&str],
        timeout_ms: u32,
        max_bytes: u64,
    ) -> Result<(u64, String), String> {
        let resultado = (|| -> Result<(u64, String), String> {
            let (_session, _connect, request) =
                abrir_peticion_get(url, user_agent, None, hosts_permitidos, timeout_ms)?;

            let mut archivo = File::create(destino)
                .map_err(|e| format!("No se pudo crear el archivo temporal: {e}"))?;
            let mut hasher = Sha256::new();
            let mut total: u64 = 0;
            let mut chunk = vec![0u8; 64 * 1024];

            loop {
                let mut disponibles: u32 = 0;
                unsafe { WinHttpQueryDataAvailable(request.raw(), &mut disponibles) }
                    .map_err(|e| format!("Error consultando datos de descarga: {e}"))?;
                if disponibles == 0 {
                    break;
                }
                let a_leer = (disponibles as usize).min(chunk.len()) as u32;
                let mut leidos: u32 = 0;
                unsafe {
                    WinHttpReadData(
                        request.raw(),
                        chunk.as_mut_ptr() as *mut c_void,
                        a_leer,
                        &mut leidos,
                    )
                }
                .map_err(|e| format!("Error leyendo datos de descarga: {e}"))?;
                if leidos == 0 {
                    break;
                }
                total = total.saturating_add(leidos as u64);
                if total > max_bytes {
                    return Err(format!(
                        "La descarga supera el límite máximo permitido ({max_bytes} bytes)"
                    ));
                }
                let datos = &chunk[..leidos as usize];
                archivo
                    .write_all(datos)
                    .map_err(|e| format!("Error escribiendo archivo descargado: {e}"))?;
                hasher.update(datos);
            }

            archivo
                .flush()
                .map_err(|e| format!("Error vaciando búfer de archivo descargado: {e}"))?;
            let digest = hasher.finalize();
            let mut hex = String::with_capacity(64);
            for b in digest {
                use std::fmt::Write as _;
                let _ = write!(&mut hex, "{b:02x}");
            }
            Ok((total, hex))
        })();

        if resultado.is_err() {
            let _ = std::fs::remove_file(destino);
        }
        resultado
    }
}

#[cfg(not(windows))]
mod imp {
    use std::path::Path;

    pub fn get_texto(
        _url: &str,
        _user_agent: &str,
        _accept: Option<&str>,
        _hosts_permitidos: &[&str],
        _timeout_ms: u32,
        _max_bytes: usize,
    ) -> Result<String, String> {
        Err("WinHTTP solo está disponible en Windows".to_string())
    }

    pub fn descargar_archivo_con_sha256(
        _url: &str,
        _destino: &Path,
        _user_agent: &str,
        _hosts_permitidos: &[&str],
        _timeout_ms: u32,
        _max_bytes: u64,
    ) -> Result<(u64, String), String> {
        Err("WinHTTP solo está disponible en Windows".to_string())
    }
}

/// Realiza una petición HTTPS GET con WinHTTP y devuelve el cuerpo como UTF-8.
pub fn get_texto(
    url: &str,
    user_agent: &str,
    accept: Option<&str>,
    hosts_permitidos: &[&str],
    timeout_ms: u32,
    max_bytes: usize,
) -> Result<String, String> {
    imp::get_texto(
        url,
        user_agent,
        accept,
        hosts_permitidos,
        timeout_ms,
        max_bytes,
    )
}

/// Descarga un archivo por HTTPS en streaming a `destino` calculando su SHA-256
/// sobre la marcha. Si falla o supera `max_bytes`, borra `destino` antes de
/// devolver `Err`. Devuelve `Ok((bytes_escritos, sha256_hex_minusculas))`.
pub fn descargar_archivo_con_sha256(
    url: &str,
    destino: &Path,
    user_agent: &str,
    hosts_permitidos: &[&str],
    timeout_ms: u32,
    max_bytes: u64,
) -> Result<(u64, String), String> {
    imp::descargar_archivo_con_sha256(
        url,
        destino,
        user_agent,
        hosts_permitidos,
        timeout_ms,
        max_bytes,
    )
}

// ---------------------------------------------------------------------------
// Pruebas unitarias (100 % puras, sin red)
// ---------------------------------------------------------------------------

#[cfg(test)]
mod pruebas {
    use super::*;

    #[test]
    fn parsear_url_https_valida_casos_reales() {
        let u = parsear_url_https(
            "https://api.github.com/repos/megatrondst/DSTForge/releases/latest",
            &["api.github.com"],
        )
        .expect("URL válida");
        assert_eq!(u.host, "api.github.com");
        assert_eq!(u.puerto, 443);
        assert_eq!(
            u.ruta_y_query,
            "/repos/megatrondst/DSTForge/releases/latest"
        );

        let u2 = parsear_url_https(
            "https://API.IPIFY.ORG:8443?format=json#ignorado",
            &["api.ipify.org"],
        )
        .expect("case-insensitive + puerto + query");
        assert_eq!(u2.host, "api.ipify.org");
        assert_eq!(u2.puerto, 8443);
        assert_eq!(u2.ruta_y_query, "/?format=json");

        let u3 = parsear_url_https("https://api.ipify.org", &["api.ipify.org"])
            .expect("sin ruta explícita");
        assert_eq!(u3.ruta_y_query, "/");
    }

    #[test]
    fn parsear_url_https_rechaza_esquemas_hosts_y_trucos() {
        let permitidos = &["github.com", "api.github.com"];
        // Esquemas no HTTPS.
        assert!(parsear_url_https("http://github.com/a", permitidos).is_err());
        assert!(parsear_url_https("file:///C:/Windows/win.ini", permitidos).is_err());
        assert!(parsear_url_https("ftp://github.com/a", permitidos).is_err());
        // Credenciales user@host.
        assert!(parsear_url_https("https://user@github.com/a", permitidos).is_err());
        assert!(parsear_url_https("https://user:pass@github.com/a", permitidos).is_err());
        // Host sufijo malicioso.
        assert!(parsear_url_https("https://github.com.evil.com/a", permitidos).is_err());
        assert!(parsear_url_https("https://evilgithub.com/a", permitidos).is_err());
        // Segmentos '..'.
        assert!(parsear_url_https("https://github.com/a/../b", permitidos).is_err());
        assert!(parsear_url_https("https://github.com/a/%2e%2e/b", permitidos).is_err());
        // Espacios y controles.
        assert!(parsear_url_https("https://github.com/a b", permitidos).is_err());
        assert!(parsear_url_https(" https://github.com/a", permitidos).is_err());
        assert!(parsear_url_https("https://github.com/a\r\nX: 1", permitidos).is_err());
        // Puertos vacíos o inválidos.
        assert!(parsear_url_https("https://github.com:/a", permitidos).is_err());
        assert!(parsear_url_https("https://github.com:0/a", permitidos).is_err());
        assert!(parsear_url_https("https://github.com:99999/a", permitidos).is_err());
        assert!(parsear_url_https("https://github.com:abc/a", permitidos).is_err());
    }

    #[test]
    fn resolver_location_relativo_y_absoluto() {
        let actual = UrlHttps {
            host: "github.com".to_string(),
            puerto: 443,
            ruta_y_query: "/megatrondst/DSTForge/releases/download/v2.3.0/dstforge.exe".to_string(),
        };

        // Absoluta.
        assert_eq!(
            resolver_location(
                &actual,
                "https://objects.githubusercontent.com/github-production-release-asset/123"
            )
            .unwrap(),
            "https://objects.githubusercontent.com/github-production-release-asset/123"
        );
        // Scheme-relative.
        assert_eq!(
            resolver_location(&actual, "//objects.githubusercontent.com/file.exe").unwrap(),
            "https://objects.githubusercontent.com/file.exe"
        );
        // Ruta absoluta en mismo host.
        assert_eq!(
            resolver_location(&actual, "/otro/camino?x=1").unwrap(),
            "https://github.com/otro/camino?x=1"
        );
        // Ruta relativa al directorio actual.
        assert_eq!(
            resolver_location(&actual, "otro.exe").unwrap(),
            "https://github.com/megatrondst/DSTForge/releases/download/v2.3.0/otro.exe"
        );
        // Solo query relativa.
        assert_eq!(
            resolver_location(&actual, "?token=abc").unwrap(),
            "https://github.com/megatrondst/DSTForge/releases/download/v2.3.0/dstforge.exe?token=abc"
        );
        // Vacío o con control → error.
        assert!(resolver_location(&actual, "   ").is_err());
        assert!(resolver_location(&actual, "https://github.com/a b").is_err());
    }
}
