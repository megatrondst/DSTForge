//! Acceso nativo al Registro de Windows vía Win32 (`windows::Win32::System::Registry`).
//!
//! Sustituye las invocaciones a PowerShell usadas para leer, comprobar,
//! enumerar, escribir y eliminar claves/valores del Registro en `ajustes.rs` y
//! `sistema.rs`. 100 % offline, sin subprocesos y con cierre determinista de
//! handles mediante el guard RAII [`RegKey`].

use serde_json::Value;

#[cfg(windows)]
use windows::core::{PCWSTR, PWSTR};
#[cfg(windows)]
use windows::Win32::Foundation::{
    ERROR_ACCESS_DENIED, ERROR_FILE_NOT_FOUND, ERROR_MORE_DATA, ERROR_NO_MORE_ITEMS,
    ERROR_PATH_NOT_FOUND, ERROR_SUCCESS, WIN32_ERROR,
};
#[cfg(windows)]
use windows::Win32::System::Registry::{
    RegCloseKey, RegCreateKeyExW, RegDeleteTreeW, RegDeleteValueW, RegEnumValueW, RegOpenKeyExW,
    RegQueryValueExW, RegSetValueExW, HKEY, HKEY_CLASSES_ROOT, HKEY_CURRENT_CONFIG,
    HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, HKEY_USERS, KEY_READ, KEY_SET_VALUE, REG_BINARY,
    REG_DWORD, REG_EXPAND_SZ, REG_MULTI_SZ, REG_OPTION_NON_VOLATILE, REG_QWORD, REG_SZ,
    REG_VALUE_TYPE,
};

/// Mensaje estándar cuando Win32 devuelve `ERROR_ACCESS_DENIED`.
const MSG_PERMISO_DENEGADO: &str =
    "Permiso denegado: se requieren privilegios de administrador para modificar esta clave del Registro";

/// Devuelve `true` si el mensaje de error producido por este módulo corresponde
/// a un fallo de permisos (`ERROR_ACCESS_DENIED`).
pub fn es_error_permiso(msg: &str) -> bool {
    msg.to_lowercase().contains("permiso denegado")
}

// ---------------------------------------------------------------------------
// Conversión UTF-16 y decodificación de tipos binarios (puros y testeables)
// ---------------------------------------------------------------------------

/// Codifica una cadena Rust a UTF-16 con terminador nulo (`\0`).
fn a_utf16_nulo(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

/// Codifica una cadena Rust a bytes UTF-16LE con terminador nulo (`\0\0`).
fn codificar_utf16_sz(s: &str) -> Vec<u8> {
    let mut out = Vec::with_capacity((s.len() + 1) * 2);
    for u in a_utf16_nulo(s) {
        out.extend_from_slice(&u.to_le_bytes());
    }
    out
}

/// Codifica una lista de cadenas a bytes UTF-16LE en formato `REG_MULTI_SZ`
/// (cada cadena terminada en `\0` y doble `\0` al final).
fn codificar_utf16_multi_sz(items: &[String]) -> Vec<u8> {
    let mut out = Vec::new();
    if items.is_empty() {
        out.extend_from_slice(&[0u8, 0u8, 0u8, 0u8]);
        return out;
    }
    for s in items {
        for u in s.encode_utf16() {
            if u != 0 {
                out.extend_from_slice(&u.to_le_bytes());
            }
        }
        out.extend_from_slice(&[0u8, 0u8]);
    }
    out.extend_from_slice(&[0u8, 0u8]);
    out
}

/// Decodifica bytes UTF-16LE (`REG_SZ` / `REG_EXPAND_SZ`) recortando los `\0`
/// finales.
fn decodificar_utf16_sz(bytes: &[u8]) -> String {
    let mut unidades: Vec<u16> = bytes
        .as_chunks::<2>()
        .0
        .iter()
        .map(|&par| u16::from_le_bytes(par))
        .collect();
    while unidades.last() == Some(&0) {
        unidades.pop();
    }
    String::from_utf16_lossy(&unidades)
}

/// Decodifica bytes UTF-16LE en formato `REG_MULTI_SZ`, separando por `\0`
/// hasta el doble `\0` (o el final del buffer).
fn decodificar_utf16_multi_sz(bytes: &[u8]) -> Vec<String> {
    let unidades: Vec<u16> = bytes
        .as_chunks::<2>()
        .0
        .iter()
        .map(|&par| u16::from_le_bytes(par))
        .collect();
    let mut resultado = Vec::new();
    let mut inicio = 0usize;
    while inicio < unidades.len() {
        if unidades[inicio] == 0 {
            // Doble terminador (o lista vacía): fin de REG_MULTI_SZ.
            break;
        }
        let mut fin = inicio;
        while fin < unidades.len() && unidades[fin] != 0 {
            fin += 1;
        }
        resultado.push(String::from_utf16_lossy(&unidades[inicio..fin]));
        inicio = fin + 1;
    }
    resultado
}

/// Decodifica un `REG_DWORD` (4 bytes little-endian).
fn decodificar_dword(bytes: &[u8]) -> Option<u32> {
    if bytes.len() < 4 {
        return None;
    }
    Some(u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]))
}

/// Decodifica un `REG_QWORD` (8 bytes little-endian).
fn decodificar_qword(bytes: &[u8]) -> Option<u64> {
    if bytes.len() < 8 {
        return None;
    }
    Some(u64::from_le_bytes([
        bytes[0], bytes[1], bytes[2], bytes[3], bytes[4], bytes[5], bytes[6], bytes[7],
    ]))
}

// ---------------------------------------------------------------------------
// Implementación Windows (Win32)
// ---------------------------------------------------------------------------

#[cfg(windows)]
struct RegKey(HKEY);

#[cfg(windows)]
impl Drop for RegKey {
    fn drop(&mut self) {
        if !self.0.is_invalid() {
            unsafe {
                let _ = RegCloseKey(self.0);
            }
        }
    }
}

/// Resuelve el nombre de colmena (`HKCU`, `HKLM`, `HKCR`, `HKU`, `HKCC`,
/// insensible a mayúsculas) a su handle raíz Win32.
#[cfg(windows)]
fn resolver_colmena(colmena: &str) -> Option<HKEY> {
    match colmena.trim().to_ascii_uppercase().as_str() {
        "HKCU" => Some(HKEY_CURRENT_USER),
        "HKLM" => Some(HKEY_LOCAL_MACHINE),
        "HKCR" => Some(HKEY_CLASSES_ROOT),
        "HKU" => Some(HKEY_USERS),
        "HKCC" => Some(HKEY_CURRENT_CONFIG),
        _ => None,
    }
}

#[cfg(windows)]
fn formatear_error_win32(contexto: &str, err: WIN32_ERROR) -> String {
    if err == ERROR_ACCESS_DENIED {
        return MSG_PERMISO_DENEGADO.to_string();
    }
    format!("{contexto} (Win32 error {})", err.0)
}

#[cfg(windows)]
fn convertir_valor_leido(tipo: REG_VALUE_TYPE, bytes: &[u8]) -> (String, Value) {
    match tipo {
        REG_SZ => (
            "REG_SZ".to_string(),
            Value::String(decodificar_utf16_sz(bytes)),
        ),
        REG_EXPAND_SZ => (
            "REG_EXPAND_SZ".to_string(),
            Value::String(decodificar_utf16_sz(bytes)),
        ),
        REG_DWORD => {
            let v = decodificar_dword(bytes)
                .map(|n| Value::from(n as i64))
                .unwrap_or(Value::Null);
            ("REG_DWORD".to_string(), v)
        }
        REG_QWORD => {
            let v = decodificar_qword(bytes)
                .map(Value::from)
                .unwrap_or(Value::Null);
            ("REG_QWORD".to_string(), v)
        }
        REG_MULTI_SZ => {
            let arr = decodificar_utf16_multi_sz(bytes)
                .into_iter()
                .map(Value::String)
                .collect();
            ("REG_MULTI_SZ".to_string(), Value::Array(arr))
        }
        REG_BINARY => ("REG_BINARY".to_string(), Value::Null),
        _ => ("REG_BINARY".to_string(), Value::Null),
    }
}

#[cfg(windows)]
fn valor_enumerado_a_texto(tipo: REG_VALUE_TYPE, bytes: &[u8]) -> (String, String) {
    match tipo {
        REG_SZ => ("REG_SZ".to_string(), decodificar_utf16_sz(bytes)),
        REG_EXPAND_SZ => ("REG_EXPAND_SZ".to_string(), decodificar_utf16_sz(bytes)),
        REG_DWORD => (
            format!("tipo_{}", tipo.0),
            decodificar_dword(bytes)
                .map(|n| n.to_string())
                .unwrap_or_default(),
        ),
        REG_QWORD => (
            format!("tipo_{}", tipo.0),
            decodificar_qword(bytes)
                .map(|n| n.to_string())
                .unwrap_or_default(),
        ),
        REG_MULTI_SZ => (
            format!("tipo_{}", tipo.0),
            decodificar_utf16_multi_sz(bytes).join(", "),
        ),
        _ => (format!("tipo_{}", tipo.0), String::new()),
    }
}

/// Lee un valor del Registro. Devuelve `(existe, tipo_nombre, valor)`.
/// Nunca entra en pánico: si la clave o el valor no existen devuelve
/// `(false, None, None)`.
#[cfg(windows)]
pub fn leer_valor(
    colmena: &str,
    subclave: &str,
    nombre: &str,
) -> (bool, Option<String>, Option<Value>) {
    let Some(raiz) = resolver_colmena(colmena) else {
        return (false, None, None);
    };
    let subclave_w = a_utf16_nulo(subclave);
    let nombre_w = a_utf16_nulo(nombre);

    let mut raw = HKEY::default();
    let rc = unsafe {
        RegOpenKeyExW(
            raiz,
            PCWSTR::from_raw(subclave_w.as_ptr()),
            0,
            KEY_READ,
            &mut raw,
        )
    };
    if rc != ERROR_SUCCESS {
        return (false, None, None);
    }
    let key = RegKey(raw);

    let mut tipo = REG_VALUE_TYPE(0);
    let mut tam = 0u32;
    let rc = unsafe {
        RegQueryValueExW(
            key.0,
            PCWSTR::from_raw(nombre_w.as_ptr()),
            None,
            Some(&mut tipo),
            None,
            Some(&mut tam),
        )
    };
    if rc != ERROR_SUCCESS {
        return (false, None, None);
    }

    let mut buf = vec![0u8; tam as usize];
    if tam > 0 {
        for _ in 0..2 {
            let mut tam2 = buf.len() as u32;
            let rc2 = unsafe {
                RegQueryValueExW(
                    key.0,
                    PCWSTR::from_raw(nombre_w.as_ptr()),
                    None,
                    Some(&mut tipo),
                    Some(buf.as_mut_ptr()),
                    Some(&mut tam2),
                )
            };
            if rc2 == ERROR_SUCCESS {
                buf.truncate(tam2 as usize);
                let (tipo_str, val) = convertir_valor_leido(tipo, &buf);
                return (true, Some(tipo_str), Some(val));
            }
            if rc2 == ERROR_MORE_DATA && (tam2 as usize) > buf.len() {
                buf.resize(tam2 as usize, 0);
                continue;
            }
            return (false, None, None);
        }
        return (false, None, None);
    }

    let (tipo_str, val) = convertir_valor_leido(tipo, &buf);
    (true, Some(tipo_str), Some(val))
}

/// Comprueba si existe la clave indicada en el Registro.
#[cfg(windows)]
pub fn existe_clave(colmena: &str, subclave: &str) -> bool {
    let Some(raiz) = resolver_colmena(colmena) else {
        return false;
    };
    let subclave_w = a_utf16_nulo(subclave);
    let mut raw = HKEY::default();
    let rc = unsafe {
        RegOpenKeyExW(
            raiz,
            PCWSTR::from_raw(subclave_w.as_ptr()),
            0,
            KEY_READ,
            &mut raw,
        )
    };
    if rc == ERROR_SUCCESS {
        let _key = RegKey(raw);
        true
    } else {
        false
    }
}

/// Crea/abre la subclave y escribe un valor del tipo indicado.
/// Soporta `"REG_SZ"`, `"REG_EXPAND_SZ"`, `"REG_DWORD"`, `"REG_QWORD"` y
/// `"REG_MULTI_SZ"`. Valida que `valor` coincida con `tipo`.
#[cfg(windows)]
pub fn escribir_valor(
    colmena: &str,
    subclave: &str,
    nombre: &str,
    tipo: &str,
    valor: &Value,
) -> (bool, String) {
    let Some(raiz) = resolver_colmena(colmena) else {
        return (false, format!("Colmena de Registro no válida: {colmena}"));
    };

    let (reg_tipo, datos): (REG_VALUE_TYPE, Vec<u8>) = match tipo {
        "REG_SZ" => match valor.as_str() {
            Some(s) => (REG_SZ, codificar_utf16_sz(s)),
            None => return (false, format!("El valor de {nombre} no es una cadena")),
        },
        "REG_EXPAND_SZ" => match valor.as_str() {
            Some(s) => (REG_EXPAND_SZ, codificar_utf16_sz(s)),
            None => return (false, format!("El valor de {nombre} no es una cadena")),
        },
        "REG_DWORD" => {
            let num = valor
                .as_u64()
                .and_then(|n| u32::try_from(n).ok())
                .or_else(|| valor.as_i64().and_then(|n| u32::try_from(n).ok()))
                .or_else(|| {
                    valor
                        .as_i64()
                        .and_then(|n| i32::try_from(n).ok())
                        .map(|n| n as u32)
                });
            match num {
                Some(n) => (REG_DWORD, n.to_le_bytes().to_vec()),
                None => {
                    return (
                        false,
                        format!("El valor de {nombre} no es un entero DWORD válido"),
                    )
                }
            }
        }
        "REG_QWORD" => {
            let num = valor.as_u64().or_else(|| valor.as_i64().map(|n| n as u64));
            match num {
                Some(n) => (REG_QWORD, n.to_le_bytes().to_vec()),
                None => {
                    return (
                        false,
                        format!("El valor de {nombre} no es un entero QWORD válido"),
                    )
                }
            }
        }
        "REG_MULTI_SZ" => match valor.as_array() {
            Some(arr) => {
                let mut cadenas = Vec::with_capacity(arr.len());
                for item in arr {
                    match item.as_str() {
                        Some(s) => cadenas.push(s.to_string()),
                        None => {
                            return (
                                false,
                                format!("El valor de {nombre} debe ser una lista de cadenas"),
                            );
                        }
                    }
                }
                (REG_MULTI_SZ, codificar_utf16_multi_sz(&cadenas))
            }
            None => return (false, format!("El valor de {nombre} no es una lista")),
        },
        _ => return (false, format!("Tipo de Registro no soportado: {tipo}")),
    };

    let subclave_w = a_utf16_nulo(subclave);
    let nombre_w = a_utf16_nulo(nombre);

    let mut raw = HKEY::default();
    let rc = unsafe {
        RegCreateKeyExW(
            raiz,
            PCWSTR::from_raw(subclave_w.as_ptr()),
            0,
            PCWSTR::null(),
            REG_OPTION_NON_VOLATILE,
            KEY_SET_VALUE,
            None,
            &mut raw,
            None,
        )
    };
    if rc != ERROR_SUCCESS {
        return (
            false,
            formatear_error_win32("No se pudo abrir o crear la clave de Registro", rc),
        );
    }
    let key = RegKey(raw);

    let rc = unsafe {
        RegSetValueExW(
            key.0,
            PCWSTR::from_raw(nombre_w.as_ptr()),
            0,
            reg_tipo,
            Some(&datos),
        )
    };
    if rc == ERROR_SUCCESS {
        (true, String::new())
    } else {
        (
            false,
            formatear_error_win32("No se pudo escribir el valor en el Registro", rc),
        )
    }
}

/// Elimina un valor de una clave del Registro. Idempotente: si la clave o el
/// valor no existen, devuelve `(true, String::new())`.
#[cfg(windows)]
pub fn borrar_valor(colmena: &str, subclave: &str, nombre: &str) -> (bool, String) {
    let Some(raiz) = resolver_colmena(colmena) else {
        return (false, format!("Colmena de Registro no válida: {colmena}"));
    };
    let subclave_w = a_utf16_nulo(subclave);
    let nombre_w = a_utf16_nulo(nombre);

    let mut raw = HKEY::default();
    let rc = unsafe {
        RegOpenKeyExW(
            raiz,
            PCWSTR::from_raw(subclave_w.as_ptr()),
            0,
            KEY_SET_VALUE,
            &mut raw,
        )
    };
    if rc == ERROR_FILE_NOT_FOUND || rc == ERROR_PATH_NOT_FOUND {
        return (true, String::new());
    }
    if rc != ERROR_SUCCESS {
        return (
            false,
            formatear_error_win32("No se pudo abrir la clave de Registro para borrar", rc),
        );
    }
    let key = RegKey(raw);

    let rc = unsafe { RegDeleteValueW(key.0, PCWSTR::from_raw(nombre_w.as_ptr())) };
    if rc == ERROR_SUCCESS || rc == ERROR_FILE_NOT_FOUND || rc == ERROR_PATH_NOT_FOUND {
        (true, String::new())
    } else {
        (
            false,
            formatear_error_win32("No se pudo eliminar el valor del Registro", rc),
        )
    }
}

/// Crea/abre la subclave y escribe su valor por defecto (`(Default)`) como
/// `REG_SZ` con cadena vacía `""`.
#[cfg(windows)]
pub fn escribir_clave_vacia(colmena: &str, subclave: &str) -> (bool, String) {
    let Some(raiz) = resolver_colmena(colmena) else {
        return (false, format!("Colmena de Registro no válida: {colmena}"));
    };
    let subclave_w = a_utf16_nulo(subclave);

    let mut raw = HKEY::default();
    let rc = unsafe {
        RegCreateKeyExW(
            raiz,
            PCWSTR::from_raw(subclave_w.as_ptr()),
            0,
            PCWSTR::null(),
            REG_OPTION_NON_VOLATILE,
            KEY_SET_VALUE,
            None,
            &mut raw,
            None,
        )
    };
    if rc != ERROR_SUCCESS {
        return (
            false,
            formatear_error_win32("No se pudo crear la clave de Registro", rc),
        );
    }
    let key = RegKey(raw);

    let vacio_utf16 = [0u8, 0u8];
    let rc = unsafe { RegSetValueExW(key.0, PCWSTR::null(), 0, REG_SZ, Some(&vacio_utf16)) };
    if rc == ERROR_SUCCESS {
        (true, String::new())
    } else {
        (
            false,
            formatear_error_win32("No se pudo escribir el valor por defecto", rc),
        )
    }
}

/// Elimina la subclave y todo su subárbol con `RegDeleteTreeW`.
/// Idempotente: si la clave no existe devuelve `(true, String::new())`.
#[cfg(windows)]
pub fn eliminar_clave(colmena: &str, subclave: &str) -> (bool, String) {
    let Some(raiz) = resolver_colmena(colmena) else {
        return (false, format!("Colmena de Registro no válida: {colmena}"));
    };
    if subclave.trim().is_empty() {
        return (false, "Subclave de Registro vacía".to_string());
    }
    let subclave_w = a_utf16_nulo(subclave);

    let rc = unsafe { RegDeleteTreeW(raiz, PCWSTR::from_raw(subclave_w.as_ptr())) };
    if rc == ERROR_SUCCESS || rc == ERROR_FILE_NOT_FOUND || rc == ERROR_PATH_NOT_FOUND {
        (true, String::new())
    } else {
        (
            false,
            formatear_error_win32("No se pudo eliminar la clave de Registro", rc),
        )
    }
}

/// Enumera todos los valores de una clave de Registro.
/// Devuelve `(nombre, tipo_str, valor_string)` omitiendo nombres vacíos o solo
/// espacios. Si la clave no existe o no se puede abrir devuelve `Vec::new()`.
#[cfg(windows)]
pub fn enumerar_valores(colmena: &str, subclave: &str) -> Vec<(String, String, String)> {
    let Some(raiz) = resolver_colmena(colmena) else {
        return Vec::new();
    };
    let subclave_w = a_utf16_nulo(subclave);

    let mut raw = HKEY::default();
    let rc = unsafe {
        RegOpenKeyExW(
            raiz,
            PCWSTR::from_raw(subclave_w.as_ptr()),
            0,
            KEY_READ,
            &mut raw,
        )
    };
    if rc != ERROR_SUCCESS {
        return Vec::new();
    }
    let key = RegKey(raw);

    let mut resultados = Vec::new();
    let mut name_buf = vec![0u16; 256];
    let mut data_buf = vec![0u8; 512];
    let mut indice = 0u32;

    loop {
        let mut intentos = 0u8;
        let (rc, name_len, tipo, data_len) = loop {
            let mut n_len = name_buf.len() as u32;
            let mut d_len = data_buf.len() as u32;
            let mut tipo_raw = 0u32;

            let rc = unsafe {
                RegEnumValueW(
                    key.0,
                    indice,
                    PWSTR::from_raw(name_buf.as_mut_ptr()),
                    &mut n_len,
                    None,
                    Some(&mut tipo_raw),
                    Some(data_buf.as_mut_ptr()),
                    Some(&mut d_len),
                )
            };

            if rc == ERROR_MORE_DATA && intentos < 3 {
                intentos += 1;
                if (d_len as usize) > data_buf.len() {
                    data_buf.resize(d_len as usize, 0);
                } else if name_buf.len() < 16_384 {
                    name_buf.resize(16_384, 0);
                } else {
                    data_buf.resize(data_buf.len().saturating_mul(2), 0);
                }
                continue;
            }
            break (rc, n_len, REG_VALUE_TYPE(tipo_raw), d_len);
        };

        if rc == ERROR_NO_MORE_ITEMS {
            break;
        }
        if rc != ERROR_SUCCESS {
            break;
        }

        indice += 1;
        let nombre = String::from_utf16_lossy(&name_buf[..(name_len as usize).min(name_buf.len())]);
        if nombre.trim().is_empty() {
            continue;
        }
        let datos = &data_buf[..(data_len as usize).min(data_buf.len())];
        let (tipo_str, valor_str) = valor_enumerado_a_texto(tipo, datos);
        resultados.push((nombre, tipo_str, valor_str));
    }

    resultados
}

// ---------------------------------------------------------------------------
// Stubs para plataformas no Windows
// ---------------------------------------------------------------------------

#[cfg(not(windows))]
pub fn leer_valor(
    _colmena: &str,
    _subclave: &str,
    _nombre: &str,
) -> (bool, Option<String>, Option<Value>) {
    (false, None, None)
}

#[cfg(not(windows))]
pub fn existe_clave(_colmena: &str, _subclave: &str) -> bool {
    false
}

#[cfg(not(windows))]
pub fn escribir_valor(
    _colmena: &str,
    _subclave: &str,
    _nombre: &str,
    _tipo: &str,
    _valor: &Value,
) -> (bool, String) {
    (
        false,
        "El Registro solo está disponible en Windows".to_string(),
    )
}

#[cfg(not(windows))]
pub fn borrar_valor(_colmena: &str, _subclave: &str, _nombre: &str) -> (bool, String) {
    (
        false,
        "El Registro solo está disponible en Windows".to_string(),
    )
}

#[cfg(not(windows))]
pub fn escribir_clave_vacia(_colmena: &str, _subclave: &str) -> (bool, String) {
    (
        false,
        "El Registro solo está disponible en Windows".to_string(),
    )
}

#[cfg(not(windows))]
pub fn eliminar_clave(_colmena: &str, _subclave: &str) -> (bool, String) {
    (
        false,
        "El Registro solo está disponible en Windows".to_string(),
    )
}

#[cfg(not(windows))]
pub fn enumerar_valores(_colmena: &str, _subclave: &str) -> Vec<(String, String, String)> {
    Vec::new()
}

// ---------------------------------------------------------------------------
// Tests unitarios y de integración
// ---------------------------------------------------------------------------

#[cfg(test)]
mod pruebas {
    use super::*;
    use serde_json::json;

    #[test]
    fn codificacion_y_decodificacion_utf16_y_enteros() {
        let bytes_sz = codificar_utf16_sz("Hola DSTForge ñáé");
        assert_eq!(decodificar_utf16_sz(&bytes_sz), "Hola DSTForge ñáé");

        let bytes_vacio = codificar_utf16_sz("");
        assert_eq!(decodificar_utf16_sz(&bytes_vacio), "");

        let lista = vec![
            "primero".to_string(),
            "segundo con espacios".to_string(),
            "tercero".to_string(),
        ];
        let bytes_multi = codificar_utf16_multi_sz(&lista);
        assert_eq!(decodificar_utf16_multi_sz(&bytes_multi), lista);

        let bytes_multi_vacio = codificar_utf16_multi_sz(&[]);
        assert!(decodificar_utf16_multi_sz(&bytes_multi_vacio).is_empty());

        let dw = 0x1234_5678u32.to_le_bytes();
        assert_eq!(decodificar_dword(&dw), Some(0x1234_5678));
        assert_eq!(decodificar_dword(&[1, 2]), None);

        let qw = 0x0102_0304_0506_0708u64.to_le_bytes();
        assert_eq!(decodificar_qword(&qw), Some(0x0102_0304_0506_0708));
        assert_eq!(decodificar_qword(&[1, 2, 3, 4]), None);
    }

    #[test]
    fn detectar_error_permiso() {
        assert!(es_error_permiso(MSG_PERMISO_DENEGADO));
        assert!(es_error_permiso("Permiso denegado: falta elevación"));
        assert!(!es_error_permiso(
            "No se pudo abrir la clave (Win32 error 2)"
        ));
    }

    #[cfg(windows)]
    #[test]
    fn resolver_colmenas_validas_e_invalidas() {
        assert_eq!(resolver_colmena("HKCU"), Some(HKEY_CURRENT_USER));
        assert_eq!(resolver_colmena("hkcu"), Some(HKEY_CURRENT_USER));
        assert_eq!(resolver_colmena("HKLM"), Some(HKEY_LOCAL_MACHINE));
        assert_eq!(resolver_colmena("hklm"), Some(HKEY_LOCAL_MACHINE));
        assert_eq!(resolver_colmena("HKCR"), Some(HKEY_CLASSES_ROOT));
        assert_eq!(resolver_colmena("HKU"), Some(HKEY_USERS));
        assert_eq!(resolver_colmena("HKCC"), Some(HKEY_CURRENT_CONFIG));
        assert_eq!(resolver_colmena("HK_INVALIDA"), None);
        assert_eq!(resolver_colmena(""), None);
    }

    #[cfg(windows)]
    #[test]
    fn leer_clave_real_windows_product_name() {
        let (existe, tipo, valor) = leer_valor(
            "HKLM",
            "SOFTWARE\\Microsoft\\Windows NT\\CurrentVersion",
            "ProductName",
        );
        assert!(existe, "ProductName debe existir en HKLM");
        assert_eq!(tipo.as_deref(), Some("REG_SZ"));
        let texto = valor.as_ref().and_then(Value::as_str).unwrap_or("");
        assert!(!texto.is_empty(), "ProductName no debe estar vacío");
    }

    #[cfg(windows)]
    #[test]
    fn ciclo_completo_round_trip_en_hkcu_temporal() {
        use std::time::{SystemTime, UNIX_EPOCH};

        struct LimpiadorClave {
            subclave: String,
        }
        impl Drop for LimpiadorClave {
            fn drop(&mut self) {
                let _ = eliminar_clave("HKCU", &self.subclave);
            }
        }

        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos();
        let subclave = format!("Software\\DSTForge_Test_{}_{}", std::process::id(), nanos);
        let _guard = LimpiadorClave {
            subclave: subclave.clone(),
        };

        // 1. La clave temporal no debe existir inicialmente.
        assert!(!existe_clave("HKCU", &subclave));

        // 2. Escribir y leer todos los tipos soportados.
        let (ok, err) = escribir_valor(
            "HKCU",
            &subclave,
            "ValSz",
            "REG_SZ",
            &json!("Texto de prueba"),
        );
        assert!(ok, "REG_SZ fallo: {err}");
        let (ex, tp, vl) = leer_valor("HKCU", &subclave, "ValSz");
        assert!(ex);
        assert_eq!(tp.as_deref(), Some("REG_SZ"));
        assert_eq!(vl, Some(json!("Texto de prueba")));

        let (ok, err) = escribir_valor(
            "HKCU",
            &subclave,
            "ValExpand",
            "REG_EXPAND_SZ",
            &json!("%SystemRoot%\\System32"),
        );
        assert!(ok, "REG_EXPAND_SZ fallo: {err}");
        let (ex, tp, vl) = leer_valor("HKCU", &subclave, "ValExpand");
        assert!(ex);
        assert_eq!(tp.as_deref(), Some("REG_EXPAND_SZ"));
        assert_eq!(vl, Some(json!("%SystemRoot%\\System32")));

        let (ok, err) = escribir_valor("HKCU", &subclave, "ValDword", "REG_DWORD", &json!(42));
        assert!(ok, "REG_DWORD fallo: {err}");
        let (ex, tp, vl) = leer_valor("HKCU", &subclave, "ValDword");
        assert!(ex);
        assert_eq!(tp.as_deref(), Some("REG_DWORD"));
        assert_eq!(vl, Some(json!(42)));

        let qword_val: u64 = 5_000_000_000;
        let (ok, err) = escribir_valor(
            "HKCU",
            &subclave,
            "ValQword",
            "REG_QWORD",
            &json!(qword_val),
        );
        assert!(ok, "REG_QWORD fallo: {err}");
        let (ex, tp, vl) = leer_valor("HKCU", &subclave, "ValQword");
        assert!(ex);
        assert_eq!(tp.as_deref(), Some("REG_QWORD"));
        assert_eq!(vl, Some(json!(qword_val)));

        let multi_val = json!(["alfa", "beta", "gamma"]);
        let (ok, err) = escribir_valor("HKCU", &subclave, "ValMulti", "REG_MULTI_SZ", &multi_val);
        assert!(ok, "REG_MULTI_SZ fallo: {err}");
        let (ex, tp, vl) = leer_valor("HKCU", &subclave, "ValMulti");
        assert!(ex);
        assert_eq!(tp.as_deref(), Some("REG_MULTI_SZ"));
        assert_eq!(vl, Some(multi_val));

        // Validación de tipo incorrecto.
        let (ok_bad, _) =
            escribir_valor("HKCU", &subclave, "BadDword", "REG_DWORD", &json!("no_num"));
        assert!(!ok_bad);

        assert!(existe_clave("HKCU", &subclave));

        // 3. Enumerar valores.
        let enumerados = enumerar_valores("HKCU", &subclave);
        assert_eq!(enumerados.len(), 5);
        assert!(enumerados
            .iter()
            .any(|(n, t, v)| n == "ValSz" && t == "REG_SZ" && v == "Texto de prueba"));
        assert!(enumerados.iter().any(|(n, t, v)| n == "ValExpand"
            && t == "REG_EXPAND_SZ"
            && v == "%SystemRoot%\\System32"));

        // 4. Borrar un valor y comprobar idempotencia.
        let (ok, err) = borrar_valor("HKCU", &subclave, "ValSz");
        assert!(ok, "borrar_valor fallo: {err}");
        assert_eq!(leer_valor("HKCU", &subclave, "ValSz"), (false, None, None));

        let (ok, err) = borrar_valor("HKCU", &subclave, "ValorQueNoExiste");
        assert!(ok, "borrar_valor debe ser idempotente: {err}");

        // 5. Escribir clave vacía en una subclave hija.
        let subclave_hija = format!("{subclave}\\HijaVacia");
        let (ok, err) = escribir_clave_vacia("HKCU", &subclave_hija);
        assert!(ok, "escribir_clave_vacia fallo: {err}");
        assert!(existe_clave("HKCU", &subclave_hija));
        let (ex, tp, vl) = leer_valor("HKCU", &subclave_hija, "");
        assert!(ex);
        assert_eq!(tp.as_deref(), Some("REG_SZ"));
        assert_eq!(vl, Some(json!("")));

        // 6. Eliminar todo el árbol y comprobar existencia e idempotencia.
        let (ok, err) = eliminar_clave("HKCU", &subclave);
        assert!(ok, "eliminar_clave fallo: {err}");
        assert!(!existe_clave("HKCU", &subclave));
        assert!(!existe_clave("HKCU", &subclave_hija));

        let (ok, err) = eliminar_clave("HKCU", &subclave);
        assert!(ok, "eliminar_clave debe ser idempotente: {err}");
    }
}
