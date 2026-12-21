//! DSTForge v2.0.0 — helpers compartidos por los módulos de API.
//!
//! Réplica en Rust de las utilidades transversales de `core/utils.py` y de
//! los helpers de `limpieza.py`: ejecución de PowerShell sin consola, log de
//! auditoría, respuestas JSON, validaciones (IPv4/GUID/queries), portapapeles
//! nativo (CF_UNICODETEXT), Papelera de reciclaje (SHFileOperationW con
//! FOF_ALLOWUNDO), apertura del Explorador y la allowlist SEGURO que consume
//! `POST /api/clean`.

use axum::response::IntoResponse;
use serde_json::{json, Value};
use std::time::{Duration, Instant};

// ---------------------------------------------------------------------------
// Helper único de ejecución de procesos con sondeo (v2.2 I1)
// ---------------------------------------------------------------------------

/// Cadencia del bucle de sondeo (ms): la que usaban los cuatro bucles
/// duplicados antes de consolidarse en `ejecutar_con_sondeo`.
pub const SONDEO_MS: u64 = 40;

/// Resultado de `ejecutar_con_sondeo`: código de salida, stdout/stderr
/// capturados (UTF-8 lossy, SIN recortar), banderas de timeout y de fallo de
/// spawn/sondeo. El llamador decide cómo mapearlo (Result<(), String> con
/// recorte a 240, mensajes traducidos, etc.).
pub struct SalidaProceso {
    /// Código de salida del proceso; `-1` si el proceso agotó el timeout.
    pub codigo: i32,
    /// stdout completo (sin trim).
    pub stdout: String,
    /// stderr completo (sin trim).
    pub stderr: String,
    /// `true` si se excedió el timeout y el proceso fue matado.
    pub agotado: bool,
    /// Mensaje si el spawn o el `try_wait` fallaron (el proceso no llegó a
    /// ejecutarse o se perdió el estado).
    pub fallo: Option<String>,
}

/// Ejecuta `cmd` (ya con programa/args configurados por el llamador) sin
/// ventana de consola (CREATE_NO_WINDOW), con stdout/stderr capturados por el
/// propio helper, sondeando el estado cada `SONDEO_MS` hasta `timeout`.
///
/// `on_progress` (opcional) se invoca en cada tick del sondeo antes del
/// sleep: permite a llamadores largos reportar progreso o marcar hitos sin
/// duplicar el bucle. Al terminar, o al matar por timeout, devuelve
/// `SalidaProceso`. Nunca lanza.
///
/// Este helper es la ÚNICA copia del bucle de sondeo: `ps_ejecutar`
/// (api_common), `ejecutar_proceso` (red) y `ejecutar_taskkill` (procesos)
/// delegan en él; `ps_script` (sistema) llega transitivamente vía red.
pub fn ejecutar_con_sondeo(
    cmd: &mut std::process::Command,
    timeout: Duration,
    on_progress: Option<&dyn Fn()>,
) -> SalidaProceso {
    use std::io::Read;
    use std::os::windows::process::CommandExt;
    use std::process::Stdio;

    const CREATE_NO_WINDOW: u32 = 0x0800_0000;

    let mut child = match cmd
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .creation_flags(CREATE_NO_WINDOW)
        .spawn()
    {
        Ok(c) => c,
        Err(e) => {
            return SalidaProceso {
                codigo: 1,
                stdout: String::new(),
                stderr: String::new(),
                agotado: false,
                fallo: Some(e.to_string()),
            };
        }
    };

    let stdout_pipe = child.stdout.take();
    let stderr_pipe = child.stderr.take();

    // v2.1.1 CRI-02: los dos pipes se drenan en hilos propios desde el
    // momento del spawn. Con la lectura diferida hasta `try_wait` Some, un
    // hijo que escribía más de ~4 KB (el buffer del pipe de Windows) bloqueaba
    // su escritura, el bucle nunca veía exit y todo terminaba en timeout.
    let lector_stdout = std::thread::spawn(move || {
        let mut buf = Vec::new();
        if let Some(mut pipe) = stdout_pipe {
            let _ = pipe.read_to_end(&mut buf);
        }
        buf
    });
    let lector_stderr = std::thread::spawn(move || {
        let mut buf = Vec::new();
        if let Some(mut pipe) = stderr_pipe {
            let _ = pipe.read_to_end(&mut buf);
        }
        buf
    });

    let inicio = Instant::now();
    loop {
        let estado = match child.try_wait() {
            Ok(estado) => estado,
            Err(e) => {
                let _ = child.kill();
                let _ = child.wait();
                // Se juntan los lectores antes de salir: ningún hilo huérfano.
                let out = lector_stdout.join().unwrap_or_default();
                let err = lector_stderr.join().unwrap_or_default();
                return SalidaProceso {
                    codigo: -1,
                    stdout: String::from_utf8_lossy(&out).to_string(),
                    stderr: String::from_utf8_lossy(&err).to_string(),
                    agotado: false,
                    fallo: Some(e.to_string()),
                };
            }
        };
        if let Some(estado) = estado {
            let out = lector_stdout.join().unwrap_or_default();
            let err = lector_stderr.join().unwrap_or_default();
            return SalidaProceso {
                codigo: estado.code().unwrap_or(-1),
                stdout: String::from_utf8_lossy(&out).to_string(),
                stderr: String::from_utf8_lossy(&err).to_string(),
                agotado: false,
                fallo: None,
            };
        }
        if inicio.elapsed() >= timeout {
            let _ = child.kill();
            let _ = child.wait();
            // Al morir el hijo se cierran los pipes y los lectores terminan.
            let out = lector_stdout.join().unwrap_or_default();
            let err = lector_stderr.join().unwrap_or_default();
            return SalidaProceso {
                codigo: -1,
                stdout: String::from_utf8_lossy(&out).to_string(),
                stderr: String::from_utf8_lossy(&err).to_string(),
                agotado: true,
                fallo: None,
            };
        }
        if let Some(f) = on_progress {
            f();
        }
        std::thread::sleep(Duration::from_millis(SONDEO_MS));
    }
}

// ---------------------------------------------------------------------------
// PowerShell sin consola (equivalente a _ejecutar_ps de core/utils.py)
// ---------------------------------------------------------------------------

/// Ejecuta `script` con PowerShell (`-NoProfile -NonInteractive
/// -ExecutionPolicy Bypass -Command`), sin ventana de consola y con timeout,
/// vía `ejecutar_con_sondeo`. Devuelve stdout (UTF-8 con fallback lossy) o
/// `Err(mensaje)` si el proceso falla, no existe o expira el timeout.
/// Nunca lanza.
pub fn ps_ejecutar(script: &str, timeout: Duration) -> Result<String, String> {
    use std::process::Command;

    let mut cmd = Command::new("powershell.exe");
    cmd.args([
        "-NoProfile",
        "-NonInteractive",
        "-ExecutionPolicy",
        "Bypass",
        "-Command",
        script,
    ]);
    let salida = ejecutar_con_sondeo(&mut cmd, timeout, None);

    if let Some(e) = salida.fallo {
        return Err(format!("no se pudo iniciar/ejecutar PowerShell: {e}"));
    }
    if salida.agotado {
        return Err("PowerShell excedió el tiempo límite".to_string());
    }
    if salida.codigo != 0 {
        // _stderr_: se incluye para diagnóstico (mensajes legibles).
        let detalle = salida.stderr.trim();
        return Err(format!(
            "PowerShell terminó con código {}{}",
            salida.codigo,
            if detalle.is_empty() {
                String::new()
            } else {
                format!(": {detalle}")
            }
        ));
    }
    Ok(salida.stdout)
}

/// Envuelve trabajo bloqueante (PowerShell, disco, red) en un hilo de tokio
/// para no bloquear el runtime async del servidor. Convierte errores de join
/// en `Err`.
pub async fn bloqueante<F, T>(f: F) -> Result<T, String>
where
    F: FnOnce() -> T + Send + 'static,
    T: Send + 'static,
{
    tokio::task::spawn_blocking(f)
        .await
        .map_err(|e| format!("tarea bloqueante falló: {e}"))
}

// ---------------------------------------------------------------------------
// Utilidades compartidas únicas (v2.2 I2)
// ---------------------------------------------------------------------------
// Antes vivían duplicadas en sistema.rs / diagnostico.rs / winsat.rs /
// nvme_smart.rs con pequeñas variantes; aquí vive UNA copia de cada una.

/// Limpia la salida de SFC/DISM/winsat para que sea legible en la UI y el
/// log: elimina bytes nulos (SFC emite UTF-16LE) y colapsa bloques de
/// saltos de línea repetidos (runs de líneas en blanco -> dos saltos),
/// conservando los finales de línea CRLF originales.
/// (v2.2 I2: versión única — la más completa de las dos copias duplicadas.)
pub(crate) fn limpiar_salida(texto: &str) -> String {
    if texto.is_empty() {
        return String::new();
    }
    let sin_nulos: String = texto.chars().filter(|&c| c != '\0').collect();
    // Colapso de bloques de saltos de línea repetidos (\r\n\s*\r\n(\s*\r\n)+
    // -> \r\n\r\n), replicado con un recorrido simple por líneas en blanco.
    let mut lineas: Vec<&str> = Vec::new();
    let mut blancos = 0usize;
    for linea in sin_nulos.split('\n') {
        if linea.trim().is_empty() {
            blancos += 1;
        } else {
            if !lineas.is_empty() && blancos > 0 {
                lineas.push("");
                lineas.push("");
            }
            blancos = 0;
            lineas.push(linea);
        }
    }
    lineas.join("\n").trim().to_string()
}

/// Índice del cierre que balancea el delimitador de apertura en `pos`
/// (contando también los corchetes internos), ignorando los que aparecen
/// dentro de cadenas JSON ("..." con escapes \\ y \"). None si el bloque no
/// cierra. (Réplica de `_indice_cierre_json`; única copia.)
pub(crate) fn indice_cierre_json(texto: &str, pos: usize) -> Option<usize> {
    let bytes = texto.as_bytes();
    let apertura = *bytes.get(pos)?;
    let cierre = if apertura == b'[' { b']' } else { b'}' };
    let mut nivel = 0i32;
    let mut en_cadena = false;
    let mut escape = false;
    for (i, &b) in bytes.iter().enumerate().skip(pos) {
        if en_cadena {
            if escape {
                escape = false;
            } else if b == b'\\' {
                escape = true;
            } else if b == b'"' {
                en_cadena = false;
            }
            continue;
        }
        match b {
            b'"' => en_cadena = true,
            b'[' | b'{' => nivel += 1,
            b']' | b'}' => {
                nivel -= 1;
                if nivel == 0 {
                    // El cierre debe coincidir con la apertura.
                    if b == cierre {
                        return Some(i);
                    }
                    return None;
                }
            }
            _ => {}
        }
    }
    None
}

/// Devuelve el primer bloque JSON completo de `texto` (arrays u objetos),
/// ignorando las llaves/corchetes DENTRO de cadenas JSON. None si no hay
/// bloque parseable (réplica de `_extraer_json_lista`; única copia).
pub(crate) fn extraer_json_lista(texto: &str) -> Option<Value> {
    if texto.is_empty() {
        return None;
    }
    let mut candidatos: Vec<usize> = Vec::new();
    if let Some(p) = texto.find('[') {
        candidatos.push(p);
    }
    if let Some(p) = texto.find('{') {
        candidatos.push(p);
    }
    candidatos.sort_unstable();
    for pos in candidatos {
        let Some(cierre) = indice_cierre_json(texto, pos) else {
            continue;
        };
        if let Ok(valor) = serde_json::from_str(&texto[pos..=cierre]) {
            return Some(valor);
        }
    }
    None
}

/// Normaliza el resultado de ConvertTo-Json: objeto único -> [objeto];
/// lista -> solo los objetos; None/otros -> []. (Única copia; los llamadores
/// que antes usaban la variante `&Value` pasan `Some(&valor)`.)
pub(crate) fn a_lista(obj: Option<&Value>) -> Vec<Value> {
    match obj {
        None => Vec::new(),
        Some(Value::Array(lista)) => {
            lista.iter().filter(|v| v.is_object()).cloned().collect()
        }
        Some(o @ Value::Object(_)) => vec![o.clone()],
        _ => Vec::new(),
    }
}

/// Número o None para claves CIM/NVMe (réplica de `_num_o_none`): acepta
/// números y cadenas numéricas; descarta None/bool/texto no numérico.
/// (Única copia: winsat.rs y nvme_smart.rs tenían implementaciones idénticas.)
pub(crate) fn num_o_none(valor: Option<&Value>) -> Option<f64> {
    match valor? {
        Value::Bool(_) => None,
        Value::Number(n) => n.as_f64(),
        Value::String(s) => {
            let s = s.trim();
            if s.is_empty() {
                None
            } else {
                s.parse::<f64>().ok()
            }
        }
        _ => None,
    }
}

// ---------------------------------------------------------------------------
// Log de auditoría (dstforge_log.txt)
// ---------------------------------------------------------------------------

/// Añade líneas al log de auditoría de la carpeta de datos (append, UTF-8).
/// Nunca lanza: si el log no se puede escribir, el error se ignora (igual que
/// `_escribir_log` de core/config.py).
pub fn escribir_log(lineas: &[String]) {
    use std::io::Write;
    let ruta = crate::config::ruta_log();
    if let Some(padre) = ruta.parent() {
        let _ = std::fs::create_dir_all(padre);
    }
    let Ok(mut archivo) = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(&ruta)
    else {
        return;
    };
    for linea in lineas {
        let _ = writeln!(archivo, "{linea}");
    }
}

// ---------------------------------------------------------------------------
// Respuestas JSON HTTP
// ---------------------------------------------------------------------------

/// Respuesta 200 con JSON.
pub fn json_resp(valor: Value) -> axum::response::Response {
    axum::Json(valor).into_response()
}

/// Respuesta con código de estado y JSON.
pub fn json_resp_codigo(codigo: u16, valor: Value) -> axum::response::Response {
    let estado = axum::http::StatusCode::from_u16(codigo)
        .unwrap_or(axum::http::StatusCode::INTERNAL_SERVER_ERROR);
    (
        estado,
        [(axum::http::header::CONTENT_TYPE, "application/json; charset=utf-8")],
        axum::Json(valor),
    )
        .into_response()
}

/// Respuesta de error JSON `{error: mensaje}` con el código dado.
pub fn json_error(codigo: u16, mensaje: &str) -> axum::response::Response {
    json_resp_codigo(codigo, json!({ "error": mensaje }))
}

/// Respuesta de error JSON con código de causa máquina-legible:
/// `{error: mensaje, codigo: codigo}`. El frontend distingue las causas
/// (p. ej. `requiere_admin` vs `origen_bloqueado`) sin parsear el mensaje.
pub fn json_error_codigo(
    codigo_http: u16,
    codigo: &str,
    mensaje: &str,
) -> axum::response::Response {
    json_resp_codigo(
        codigo_http,
        json!({ "error": mensaje, "codigo": codigo }),
    )
}

/// Parsea tolerante el cuerpo de un POST: JSON inválido o vacío se trata como
/// `{}` (igual que `_cuerpo_json` de limpieza.py).
pub fn cuerpo_json(cuerpo: &str) -> Value {
    serde_json::from_str(cuerpo).unwrap_or_else(|_| json!({}))
}

// ---------------------------------------------------------------------------
// Query strings
// ---------------------------------------------------------------------------

/// Decodifica un percent-encoding (+ → espacio), como `unquote_plus`.
pub fn unquote_plus(texto: &str) -> String {
    let bytes = texto.as_bytes();
    let mut salida = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'+' => {
                salida.push(b' ');
                i += 1;
            }
            b'%' if i + 2 < bytes.len() => {
                let hi = (bytes[i + 1] as char).to_digit(16);
                let lo = (bytes[i + 2] as char).to_digit(16);
                match (hi, lo) {
                    (Some(h), Some(l)) => {
                        salida.push((h * 16 + l) as u8);
                        i += 3;
                    }
                    _ => {
                        salida.push(b'%');
                        i += 1;
                    }
                }
            }
            _ => {
                salida.push(bytes[i]);
                i += 1;
            }
        }
    }
    String::from_utf8_lossy(&salida).into_owned()
}

/// Parsea una query string (`a=1&b=2`) en un mapa con claves/valores
/// decodificados y recortados (igual que el bucle de params de limpieza.py).
pub fn parse_query(query: Option<&str>) -> std::collections::HashMap<String, String> {
    let mut params = std::collections::HashMap::new();
    let Some(query) = query else { return params };
    for parte in query.split('&') {
        if let Some((k, v)) = parte.split_once('=') {
            params.insert(unquote_plus(k).trim().to_string(), unquote_plus(v).trim().to_string());
        }
    }
    params
}

// ---------------------------------------------------------------------------
// Validaciones
// ---------------------------------------------------------------------------

/// IPv4 puntual válida (4 octetos 0-255), como `_es_ipv4` de limpieza.py.
pub fn es_ipv4(texto: &str) -> bool {
    let partess: Vec<&str> = texto.split('.').collect();
    if partess.len() != 4 {
        return false;
    }
    partess.iter().all(|p| {
        !p.is_empty()
            && p.len() <= 3
            && p.chars().all(|c| c.is_ascii_digit())
            && p.parse::<u16>().map(|n| n <= 255).unwrap_or(false)
    })
}

/// GUID/UUID canónico 8-4-4-4-12 con hex (como `_es_guid_valido`).
pub fn es_guid(texto: &str) -> bool {
    let texto = texto.trim();
    if texto.len() != 36 {
        return false;
    }
    let bytes = texto.as_bytes();
    let guiones = [8usize, 13, 18, 23];
    for (i, &b) in bytes.iter().enumerate() {
        let es_guion = guiones.contains(&i);
        if es_guion {
            if b != b'-' {
                return false;
            }
        } else if !b.is_ascii_hexdigit() {
            return false;
        }
    }
    true
}

// ---------------------------------------------------------------------------
// Portapapeles nativo (CF_UNICODETEXT vía user32/kernel32)
// ---------------------------------------------------------------------------

/// Copia `texto` al portapapeles de Windows con la API nativa
/// (CF_UNICODETEXT); respaldo por PowerShell sin consola si falla. Nunca
/// lanza (equivale a `_copiar_portapapeles` de core/utils.py).
pub fn copiar_portapapeles(texto: &str) -> bool {
    #[cfg(target_os = "windows")]
    {
        if copiar_cf_unicode(texto) {
            return true;
        }
        // v2.1.1 CRI-01: respaldo por PowerShell SIN consola. El texto ya no
        // se interpola en la línea de comandos (donde `$(...)`, `$var` y el
        // backtick se expandían y el escaping de comillas no cubría todo): se
        // pasa por stdin con UTF-8 y PowerShell lo lee íntegro desde
        // [Console]::In, sin límite de comandos ni expansión de variables.
        return respaldo_set_clipboard_stdin(texto);
    }
    #[cfg(not(target_os = "windows"))]
    {
        let _ = texto;
        false
    }
}

/// Respaldo del portapapeles vía `powershell.exe Set-Clipboard` leyendo el
/// texto desde stdin (v2.1.1 CRI-01). Sin ventana de consola, con timeout de
/// 10 s. Nunca panic: ante cualquier fallo devuelve false.
#[cfg(target_os = "windows")]
fn respaldo_set_clipboard_stdin(texto: &str) -> bool {
    use std::io::Write;
    use std::os::windows::process::CommandExt;
    use std::process::Command;
    use std::process::Stdio;

    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    const TIMEOUT: Duration = Duration::from_secs(10);

    // `[Console]::In.ReadToEnd()` consume hasta EOF: el texto llega íntegro
    // por pipe (UTF-8), sin pasar por la línea de comandos.
    let mut child = match Command::new("powershell.exe")
        .args([
            "-NoProfile",
            "-NonInteractive",
            "-ExecutionPolicy",
            "Bypass",
            "-Command",
            "[Console]::InputEncoding = [System.Text.Encoding]::UTF8; Set-Clipboard -Value ([Console]::In.ReadToEnd())",
        ])
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .creation_flags(CREATE_NO_WINDOW)
        .spawn()
    {
        Ok(c) => c,
        Err(_) => return false,
    };

    // Escribir y cerrar stdin en un hilo aparte: si PowerShell aún no lee, el
    // pipe puede llenarse y `write_all` se bloquearía con el hijo vivo.
    let datos = texto.to_string(); // el hilo necesita valores propios ('static)
    let pipe_stdin = child.stdin.take();
    let escritor = std::thread::spawn(move || {
        if let Some(mut pipe) = pipe_stdin {
            let _ = pipe.write_all(datos.as_bytes());
            let _ = pipe.flush();
        }
    }); // soltar el pipe cierra stdin → EOF para PowerShell.

    let inicio = Instant::now();
    loop {
        let estado = match child.try_wait() {
            Ok(estado) => estado,
            Err(_) => {
                let _ = child.kill();
                let _ = child.wait();
                let _ = escritor.join();
                return false;
            }
        };
        if let Some(estado) = estado {
            let _ = escritor.join();
            return estado.success();
        }
        if inicio.elapsed() >= TIMEOUT {
            let _ = child.kill();
            let _ = child.wait();
            let _ = escritor.join();
            return false;
        }
        std::thread::sleep(Duration::from_millis(SONDEO_MS));
    }
}

/// Vía nativa: OpenClipboard → EmptyClipboard → GlobalAlloc(MOVEABLE) →
/// SetClipboardData(CF_UNICODETEXT) → CloseClipboard. Nunca panic: ante el
/// mínimo fallo devuelve false.
///
/// v2.1.1 IMP-14: `OpenClipboard` se reintenta hasta 5 veces (el portapapeles
/// puede estar ocupado unos ms por otro proceso) y todo camino de fallo tras
/// `GlobalAlloc` libera la memoria con `GlobalFree`. Cuando
/// `SetClipboardData` devuelve éxito el portapapeles pasa a ser propiedad de
/// Windows y la memoria NO se libera aquí.
#[cfg(target_os = "windows")]
fn copiar_cf_unicode(texto: &str) -> bool {
    use std::ffi::c_void;
    use std::os::windows::ffi::OsStrExt;

    const CF_UNICODETEXT: u32 = 13;
    const GMEM_MOVEABLE: u32 = 0x0002;

    #[link(name = "user32")]
    extern "system" {
        fn OpenClipboard(hwnd: *mut c_void) -> i32;
        fn EmptyClipboard() -> i32;
        fn CloseClipboard() -> i32;
        fn SetClipboardData(format: u32, handle: *mut c_void) -> *mut c_void;
    }
    #[link(name = "kernel32")]
    extern "system" {
        fn GlobalAlloc(flags: u32, size: usize) -> *mut c_void;
        fn GlobalFree(handle: *mut c_void) -> *mut c_void;
        fn GlobalLock(handle: *mut c_void) -> *mut c_void;
        fn GlobalUnlock(handle: *mut c_void) -> i32;
    }

    // UTF-16 con terminador nulo (contrato de CF_UNICODETEXT).
    let ancho: u16 = std::mem::size_of::<u16>() as u16;
    let unidades: Vec<u16> = std::ffi::OsStr::new(texto)
        .encode_wide()
        .chain(std::iter::once(0))
        .collect();
    let tamano = unidades.len() * ancho as usize;

    unsafe {
        // Reintento corto: otro proceso puede tener el portapapeles abierto
        // durante pocos ms (5 intentos x 15 ms de espera).
        let mut abierto = false;
        for intento in 0..5 {
            if OpenClipboard(std::ptr::null_mut()) != 0 {
                abierto = true;
                break;
            }
            if intento < 4 {
                std::thread::sleep(Duration::from_millis(15));
            }
        }
        if !abierto {
            return false;
        }
        let resultado = (|| {
            if EmptyClipboard() == 0 {
                return false;
            }
            let memoria = GlobalAlloc(GMEM_MOVEABLE, tamano);
            if memoria.is_null() {
                return false;
            }
            let destino = GlobalLock(memoria) as *mut u16;
            if destino.is_null() {
                // IMP-14: sin GlobalFree esta memoria MOVEABLE se fuga.
                GlobalFree(memoria);
                return false;
            }
            std::ptr::copy_nonoverlapping(unidades.as_ptr(), destino, unidades.len());
            GlobalUnlock(memoria);
            if SetClipboardData(CF_UNICODETEXT, memoria).is_null() {
                // Siguiendo siendo propiedad nuestra, la liberamos.
                GlobalFree(memoria);
                return false;
            }
            // Éxito: desde aquí la propiedad es del portapapeles, NO liberar.
            true
        })();
        CloseClipboard();
        resultado
    }
}

// ---------------------------------------------------------------------------
// Papelera de reciclaje (SHFileOperationW + FOF_ALLOWUNDO)
// ---------------------------------------------------------------------------

/// Envía `rutas` a la Papelera de reciclaje (recuperable, nunca borrado
/// permanente) vía SHFileOperationW con FOF_ALLOWUNDO. Devuelve
/// `(ok, movidas)`: `ok=false` si la API falló o la operación se abortó;
/// `movidas` cuenta las rutas que ya NO existen (dadas de baja de verdad).
/// Nunca lanza (equivale a `enviar_a_papelera` de core/almacenamiento.py).
pub fn enviar_a_papelera(rutas: &[String]) -> (bool, usize) {
    #[cfg(target_os = "windows")]
    {
        use std::ffi::c_void;
        use std::os::windows::ffi::OsStrExt;

        const FO_DELETE: u32 = 0x0003;
        const FOF_SILENT: u32 = 0x0004;
        const FOF_NOCONFIRMATION: u32 = 0x0010;
        const FOF_ALLOWUNDO: u32 = 0x0040;
        const FOF_NOCONFIRMMKDIR: u32 = 0x0200;
        const FOF_NOERRORUI: u32 = 0x0400;

        #[repr(C)]
        struct SHFILEOPSTRUCTW {
            hwnd_owner: *mut c_void,
            w_func: u32,
            p_from: *const u16,
            p_to: *const u16,
            f_flags: u32,
            f_any_operations_aborted: i32,
            h_name_mappings: *mut c_void,
            lpsz_progress_title: *const u16,
        }

        #[link(name = "shell32")]
        extern "system" {
            fn SHFileOperationW(ops: *mut SHFILEOPSTRUCTW) -> i32;
        }

        // pFrom: rutas unidas por \0 y terminadas en doble \0 (create_unicode_buffer
        // de Python: los \0 incrustados NO sobreviven a la conversión automática).
        let mut lista: Vec<u16> = Vec::new();
        for ruta in rutas {
            lista.extend(std::ffi::OsStr::new(ruta).encode_wide());
            lista.push(0);
        }
        lista.push(0);

        let mut ops = SHFILEOPSTRUCTW {
            hwnd_owner: std::ptr::null_mut(),
            w_func: FO_DELETE,
            p_from: lista.as_ptr(),
            p_to: std::ptr::null(),
            f_flags: FOF_SILENT | FOF_NOCONFIRMATION | FOF_ALLOWUNDO
                | FOF_NOCONFIRMMKDIR | FOF_NOERRORUI,
            f_any_operations_aborted: 0,
            h_name_mappings: std::ptr::null_mut(),
            lpsz_progress_title: std::ptr::null(),
        };
        let codigo = unsafe { SHFileOperationW(&mut ops) };
        let abortado = ops.f_any_operations_aborted;
        let ok = codigo == 0 && abortado == 0;
        // Conteo real: las rutas que ya no existen se dieron de baja.
        let movidas = rutas
            .iter()
            .filter(|r| !std::path::Path::new(r.as_str()).exists())
            .count();
        (ok, movidas)
    }
    #[cfg(not(target_os = "windows"))]
    {
        let _ = rutas;
        (false, 0)
    }
}

/// True si la ruta puede enviarse a la Papelera de reciclaje
/// (`_ruta_papelera_permitida` de core/almacenamiento.py): rechaza rutas no
/// locales, raíces de unidad, el perfil de usuario completo, los datos
/// persistentes de DSTForge, Windows, Program Files[(x86)], $Recycle.Bin y las
/// carpetas críticas de ProgramData.
pub fn ruta_papelera_permitida(ruta: &str) -> bool {
    let ruta = ruta.trim();
    if ruta.is_empty() {
        return false;
    }
    // Normaliza: absoluto + minúsculas (normcase) + separadores \.
    let abso = std::path::Path::new(ruta)
        .canonicalize()
        .unwrap_or_else(|_| std::path::PathBuf::from(ruta));
    let mut abso = abso.to_string_lossy().replace('/', "\\").to_lowercase();
    // v2.0.x (bugfix): `canonicalize()` devuelve rutas verbatim
    // («\\?\C:\...» y «\\?\UNC\servidor\recurso»). Sin quitar el prefijo,
    // bytes[0] sería '\' (no la letra de unidad) y el chequeo de formato
    // local rechazaría TODA ruta existente: ningún archivo podría enviarse a
    // la Papelera. Tras el desprefijo, las UNC siguen bloqueadas (siguen
    // empezando por '\').
    if let Some(resto) = abso.strip_prefix("\\\\?\\unc\\") {
        abso = format!("\\\\{resto}");
    } else if let Some(resto) = abso.strip_prefix("\\\\?\\") {
        abso = resto.to_string();
    }
    // Formato local X:\... (sin UNC).
    let bytes = abso.as_bytes();
    if bytes.len() < 3 || !bytes[0].is_ascii_alphabetic() || bytes[1] != b':' || bytes[2] != b'\\' {
        return false;
    }
    // Raíz de unidad sola ("c:" o "c:\"): bloquear.
    if abso.trim_end_matches('\\').len() <= 2 {
        return false;
    }
    let quitar_barras = |s: &str| s.trim_end_matches('\\').to_string();
    let perfil = quitar_barras(&normalize_home());
    if abso == quitar_barras(&perfil.replace('/', "\\").to_lowercase()) {
        return false;
    }
    let datos = crate::config::directorio_datos();
    let datos = quitar_barras(&datos.to_string_lossy().replace('/', "\\").to_lowercase());
    if abso == datos || abso.starts_with(&format!("{datos}\\")) {
        return false;
    }
    let unidad = unidad_sistema();
    let criticas = [
        format!("{unidad}Windows"),
        format!("{unidad}Program Files"),
        format!("{unidad}Program Files (x86)"),
        format!("{unidad}$Recycle.Bin"),
        format!("{unidad}ProgramData\\Microsoft"),
        format!("{unidad}ProgramData\\Packages"),
        format!("{unidad}ProgramData\\Package Cache"),
        format!("{unidad}ProgramData\\regid.1991-06.com.microsoft"),
    ];
    for d in criticas {
        let d = quitar_barras(&d.to_lowercase());
        if abso == d || abso.starts_with(&format!("{d}\\")) {
            return false;
        }
    }
    true
}

/// Ruta normalizada del perfil del usuario (`~` expandido), sin barras finales.
fn normalize_home() -> String {
    std::env::var("USERPROFILE")
        .unwrap_or_else(|_| "~".to_string())
        .trim_end_matches('\\')
        .to_string()
}

/// Unidad del sistema con separador final (`C:\`), igual que `_unidad_sistema`.
pub fn unidad_sistema() -> String {
    let drive = std::env::var("SystemDrive").unwrap_or_else(|_| "C:".to_string());
    format!("{}\\", drive.trim_end_matches('\\'))
}

/// Normaliza un nombre para emparejar apps (`_norm` de core/utils.py): sin
/// acentos (NFKD→ascii), minúsculas y solo [a-z0-9].
pub fn norm(s: &str) -> String {
    // NFKD ≈ descomposición; para los casos reales (acentos latinos) basta con
    // mapear los caracteres comunes y descartar el resto no ASCII.
    let descompuesto = desaccentuar(s);
    descompuesto
        .chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .flat_map(|c| c.to_lowercase())
        .collect()
}

/// Sustituye letras acentuadas latinas por su base (NFKD "ignore"-ascii).
fn desaccentuar(s: &str) -> String {
    let mut salida = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            'á' => salida.push('a'), 'é' => salida.push('e'), 'í' => salida.push('i'),
            'ó' => salida.push('o'), 'ú' => salida.push('u'), 'ü' => salida.push('u'),
            'ñ' => salida.push('n'), 'à' => salida.push('a'), 'è' => salida.push('e'),
            'ì' => salida.push('i'), 'ò' => salida.push('o'), 'ù' => salida.push('u'),
            'Á' => salida.push('a'), 'É' => salida.push('e'), 'Í' => salida.push('i'),
            'Ó' => salida.push('o'), 'Ú' => salida.push('u'), 'Ü' => salida.push('u'),
            'Ñ' => salida.push('n'), 'À' => salida.push('a'), 'È' => salida.push('e'),
            'Ì' => salida.push('i'), 'Ò' => salida.push('o'), 'Ù' => salida.push('u'),
            'ç' => salida.push('c'), 'Ç' => salida.push('c'),
            _ if c.is_ascii() => salida.push(c),
            _ => {} // no ASCII sin mapeo: se descarta (encode("ascii","ignore"))
        }
    }
    salida
}

// ---------------------------------------------------------------------------
// Explorador de Windows
// ---------------------------------------------------------------------------

/// Abre `carpeta` en el Explorador (lista de argumentos, sin shell).
pub fn abrir_carpeta_explorador(carpeta: &str) -> Result<(), String> {
    use std::os::windows::process::CommandExt;
    use std::process::Command;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    Command::new("explorer.exe")
        .arg(carpeta)
        .creation_flags(CREATE_NO_WINDOW)
        .spawn()
        .map(|_| ())
        .map_err(|e| format!("no se pudo abrir el Explorador: {e}"))
}

/// Selecciona `ruta` (archivo o carpeta) en el Explorador con
/// `explorer.exe /select,"ruta"`.
pub fn seleccionar_en_explorador(ruta: &str) -> Result<(), String> {
    use std::os::windows::process::CommandExt;
    use std::process::Command;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    Command::new("explorer.exe")
        .raw_arg(format!("/select,\"{}\"", ruta))
        .creation_flags(CREATE_NO_WINDOW)
        .spawn()
        .map(|_| ())
        .map_err(|e| format!("no se pudo abrir el Explorador: {e}"))
}

// ---------------------------------------------------------------------------
// Elevación UAC (ShellExecuteW "runas", bindings oficiales del crate `windows`)
// ---------------------------------------------------------------------------

/// Relanza el proceso actual como administrador vía UAC
/// (`ShellExecuteW("runas")`) usando los bindings OFICIALES del crate
/// `windows` (nada de FFI manual): `CoInitializeEx` (apartment-threaded,
/// OLE1 DDE deshabilitado) -> `ShellExecuteW` -> `CoUninitialize`. El shell
/// resuelve el verbo «runas» vía COM, y llamar a `ShellExecuteW` sin COM
/// inicializado era la causa del access violation (0xc0000005) al pulsar
/// «Elevar».
///
/// Devuelve el código RAW de `ShellExecuteW`: `<= 32` indica fallo o
/// cancelación (el usuario rechazó el aviso de UAC); `> 32` indica que el
/// relanzamiento se solicitó (el valor es un `HINSTANCE`). Los buffers
/// UTF-16 (con su `\0` final) son `Vec<u16>` que viven hasta que la llamada
/// termina.
pub fn solicitar_elevacion_uac() -> i32 {
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::ffi::OsStrExt;

        use windows::Win32::System::Com::{
            CoInitializeEx, CoUninitialize, COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE,
        };
        use windows::Win32::UI::Shell::ShellExecuteW;
        use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
        use windows::core::PCWSTR;

        let Some(exe) = std::env::current_exe().ok() else {
            return -1; // sin exe actual no se puede relanzar
        };
        let wide = |s: &str| -> Vec<u16> {
            std::ffi::OsStr::new(s)
                .encode_wide()
                .chain(std::iter::once(0))
                .collect()
        };
        // Buffers UTF-16 con `\0` final: viven hasta el final de la llamada
        // (no se sueltan antes de que ShellExecuteW lea los punteros).
        let operacion = wide("runas");
        let archivo = wide(&exe.to_string_lossy());
        let directorio = exe
            .parent()
            .map(|p| wide(&p.to_string_lossy()))
            .unwrap_or_default();
        let parametros: Vec<u16> = Vec::new(); // sin parámetros (app empaquetada)

        unsafe {
            // Apartment-threaded + OLE1 DDE deshabilitado. IMP-14: el
            // HRESULT se guarda y el `CoUninitialize` solo se llama si fue
            // `is_ok()` (S_OK o S_FALSE = esta llamada owns una inicialización
            // que hay que cerrar). Con RPC_E_CHANGED_MODE el hilo ya estaba
            // inicializado en otro modelo y un `CoUninitialize` desbalanceaba
            // el conteo de referencias de COM. ShellExecuteW funciona igual.
            let hr = CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE);
            let hinstance = ShellExecuteW(
                None,
                PCWSTR::from_raw(operacion.as_ptr()),
                PCWSTR::from_raw(archivo.as_ptr()),
                if parametros.is_empty() {
                    PCWSTR::null()
                } else {
                    PCWSTR::from_raw(parametros.as_ptr())
                },
                if directorio.is_empty() {
                    PCWSTR::null()
                } else {
                    PCWSTR::from_raw(directorio.as_ptr())
                },
                SW_SHOWNORMAL,
            );
            if hr.is_ok() {
                CoUninitialize();
            }
            // HINSTANCE es un puntero: > 32 = éxito, <= 32 = fallo/cancelado.
            hinstance.0 as i32
        }
    }
    #[cfg(not(target_os = "windows"))]
    {
        -1
    }
}

// ---------------------------------------------------------------------------
// Allowlist SEGURO (la consume POST /api/clean)
// ---------------------------------------------------------------------------

/// Allowlist ligada a un `scan_id` único: las recomendaciones generadas por
/// el último escaneo (SEGURO y CUIDADO). El índice de cada recomendación
/// dentro de `items` es su clave en la allowlist.
static SEGURO: std::sync::OnceLock<std::sync::Mutex<Seguro>> = std::sync::OnceLock::new();

fn seguro() -> &'static std::sync::Mutex<Seguro> {
    SEGURO.get_or_init(|| std::sync::Mutex::new(Seguro::default()))
}

#[derive(Default)]
struct Seguro {
    scan_id: Option<String>,
    items: Vec<Value>,
}

/// Registra la allowlist tras un escaneo completado (ambos modos).
pub fn registrar_seguro(scan_id: String, items: Vec<Value>) {
    let mut g = seguro().lock().unwrap_or_else(|e| e.into_inner());
    g.scan_id = Some(scan_id);
    g.items = items;
}

/// Lee la allowlist actual: `(scan_id, items)` o `None` si no hay escaneo
/// completado con cachés SEGURO.
pub fn leer_seguro() -> Option<(String, Vec<Value>)> {
    let g = seguro().lock().unwrap_or_else(|e| e.into_inner());
    g.scan_id
        .as_ref()
        .map(|id| (id.clone(), g.items.clone()))
}

// ---------------------------------------------------------------------------
// Formateo (para logs de auditoría)
// ---------------------------------------------------------------------------

/// Formatea bytes como `fmt_bytes` de core/utils.py ("1.5 MB", "512 B"…).
pub fn fmt_bytes(n: f64) -> String {
    let mut n = n;
    for unidad in ["B", "KB", "MB", "GB", "TB"] {
        if n.abs() < 1024.0 || unidad == "TB" {
            if unidad == "B" {
                return format!("{} B", n as i64);
            }
            return format!("{:.1} {unidad}", n);
        }
        n /= 1024.0;
    }
    format!("{n:.1} TB")
}

/// Marca de tiempo local `%Y-%m-%d %H:%M:%S` (la usan logs e historial).
pub fn marca_local() -> String {
    #[repr(C)]
    #[derive(Default)]
    struct SYSTEMTIME {
        year: u16,
        month: u16,
        day_of_week: u16,
        day: u16,
        hour: u16,
        minute: u16,
        second: u16,
        milliseconds: u16,
    }
    #[link(name = "kernel32")]
    extern "system" {
        fn GetLocalTime(lp: *mut SYSTEMTIME);
    }
    let mut tiempo = SYSTEMTIME::default();
    unsafe {
        GetLocalTime(&mut tiempo);
    }
    format!(
        "{:04}-{:02}-{:02} {:02}:{:02}:{:02}",
        tiempo.year, tiempo.month, tiempo.day, tiempo.hour, tiempo.minute, tiempo.second
    )
}

#[cfg(test)]
mod pruebas {
    use super::*;

    #[test]
    fn ipv4_valida() {
        assert!(es_ipv4("1.1.1.1"));
        assert!(es_ipv4("192.168.0.255"));
        assert!(!es_ipv4("256.1.1.1"));
        assert!(!es_ipv4("1.1.1"));
        assert!(!es_ipv4("abc"));
        assert!(!es_ipv4(""));
    }

    #[test]
    fn guid_valido() {
        assert!(es_guid("381b4222-f694-41f0-9685-ff5bb260df2e"));
        assert!(!es_guid("381b4222-f694-41f0-9685-ff5bb260df2"));
        assert!(!es_guid("zzzzb422-f694-41f0-9685-ff5bb260df2e"));
        assert!(!es_guid(""));
    }

    #[test]
    fn query_decodifica_plus_y_percent() {
        let params = parse_query(Some("host=8.8%208.8&rondas=5"));
        assert_eq!(params.get("host").map(String::as_str), Some("8.8 8.8"));
        assert_eq!(params.get("rondas").map(String::as_str), Some("5"));
        let params = parse_query(Some("a+b=1"));
        assert_eq!(params.get("a b").map(String::as_str), Some("1"));
    }

    /// v2.1.1 CRI-02: salida de >16 KB (muy por encima del buffer del pipe de
    /// Windows). Antes el hilo hijo se bloqueaba al escribir y el bucle de
    /// sondeo solo agotaba el timeout; con los lectores concurrentes debe
    /// terminar con código 0, sin `agotado` y con toda la salida capturada.
    #[test]
    fn sondeo_captura_salida_grande_sin_deadlock() {
        use std::process::Command;

        // PowerShell escribe 16 líneas de 1 KB (16 KB + saltos) por stdout.
        let mut cmd = Command::new("powershell.exe");
        cmd.args([
            "-NoProfile",
            "-NonInteractive",
            "-ExecutionPolicy",
            "Bypass",
            "-Command",
            "1..16 | ForEach-Object { ('x' * 1024) }",
        ]);
        let salida = ejecutar_con_sondeo(&mut cmd, Duration::from_secs(60), None);

        assert!(!salida.agotado, "el sondeo no debería agotar el timeout");
        assert_eq!(salida.fallo, None);
        assert_eq!(salida.codigo, 0, "stderr: {}", salida.stderr);
        let lineas: Vec<&str> = salida.stdout.lines().collect();
        assert_eq!(lineas.len(), 16, "líneas capturadas: {}", lineas.len());
        for linea in &lineas {
            assert_eq!(linea.len(), 1024);
        }
        // Total exacto: 16 KB de datos más el separador de línea.
        let esperado: usize = 16 * (1024 + 2);
        assert!(salida.stdout.len() >= 16 * 1024 && salida.stdout.len() <= esperado);
    }

    #[test]
    fn fmt_bytes_como_python() {
        assert_eq!(fmt_bytes(0.0), "0 B");
        assert_eq!(fmt_bytes(512.0), "512 B");
        assert_eq!(fmt_bytes(1536.0), "1.5 KB");
        assert_eq!(fmt_bytes(1.5 * 1024.0 * 1024.0), "1.5 MB");
    }

    #[test]
    fn cuerpo_tolerante() {
        assert_eq!(cuerpo_json(""), json!({}));
        assert_eq!(cuerpo_json("no es json"), json!({}));
        assert_eq!(cuerpo_json(r#"{"a":1}"#), json!({"a": 1}));
    }
}