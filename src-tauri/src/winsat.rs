//! DSTForge v2.0.0 — Bloque 3A: evaluación de rendimiento WinSAT
//! (`GET /api/sistema/winsat` y `POST /api/sistema/winsat/ejecutar`).
//!
//! Réplica en Rust de la sección «Evaluación de rendimiento de Windows
//! (WinSAT)» de `core/sistema.py` (líneas 1143-1336):
//!
//!   * Lectura de las puntuaciones guardadas por la última evaluación
//!     «winsat formal» con un único `Get-CimInstance Win32_WinSAT`. Si nunca
//!     se ha ejecutado, el CIM no devuelve nada y la tarjeta lo muestra como
//!     «sin datos» (`disponible: false`).
//!   * `POST /api/sistema/winsat/ejecutar` lanza «winsat formal» en un hilo
//!     en segundo plano (nunca congela axum): requiere administrador (403),
//!     rechaza solapamientos (409) y el frontend sondea el estado cada 3 s
//!     vía `tarea` del GET.
//!
//! Las sub-puntuaciones van de 0.0 a 9.9 (el índice base `WinSPRLevel` es el
//! valor mínimo de las cinco). El 0 es válido: WinSAT lo emite cuando una
//! componente no pudo puntuarse. `promedio` es la media de las sub-puntuaciones
//! VÁLIDAS (> 0) redondeada a 1 decimal.

use crate::api_common;
use serde_json::{json, Value};
use std::sync::Mutex;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

// ---------------------------------------------------------------------------
// Estado de la evaluación asíncrona (mismo patrón que mantenimiento)
// ---------------------------------------------------------------------------

/// Estado global de la evaluación WinSAT en segundo plano. El POST ejecuta el
/// trabajo en un hilo detached; el GET sólo lee este estado (nunca bloquea de
/// forma significativa: el Mutex se sostiene sólo durante copias cortas).
static WINSAT_ESTADO: Mutex<Option<Value>> = Mutex::new(None);

/// Estado inicial idéntico a `_WINSAT_ESTADO` de AAL (inicio/fin en epoch
/// segundos con 1 decimal; None = nunca corrió).
fn estado_inicial() -> Value {
    json!({
        "activo": false,
        "inicio": null,
        "fin": null,
        "duracion_s": null,
        "ok": null,
        "error": null,
        "salida": "",
        "transcurrida_s": null,
    })
}

/// Epoch actual en segundos con 1 decimal (equivalente a `time.time()`).
fn ahora_epoch() -> f64 {
    let d = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default();
    (d.as_secs_f64() * 10.0).round() / 10.0
}

/// Copia del estado con `transcurrida_s` recalculada (equivalente a
/// `estado_winsat`): si la tarea está activa, now - inicio; si no, la duración
/// final registrada.
fn estado_winsat() -> Value {
    let guardado = WINSAT_ESTADO
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .clone()
        .unwrap_or_else(estado_inicial);
    let mut estado = guardado;
    let activo = estado["activo"].as_bool().unwrap_or(false);
    let transcurrida = if activo {
        estado
            .get("inicio")
            .and_then(Value::as_f64)
            .map(|inicio| {
                let t = (ahora_epoch() - inicio).max(0.0);
                (t * 10.0).round() / 10.0
            })
    } else {
        estado.get("duracion_s").and_then(Value::as_f64)
    };
    estado["transcurrida_s"] = match transcurrida {
        Some(t) => json!(t),
        None => Value::Null,
    };
    estado
}

// ---------------------------------------------------------------------------
// Lectura de puntuaciones (Get-CimInstance Win32_WinSAT)
// ---------------------------------------------------------------------------

/// Script único de consulta (equivalente a `_WINSAT_SCRIPT`).
const WINSAT_SCRIPT: &str = "Get-CimInstance Win32_WinSAT | Select-Object WinSPRLevel, CPUScore, MemoryScore, DiskScore, GraphicsScore, D3DScore, TimeTaken | ConvertTo-Json -Compress";

/// Máximo de la escala WinSAT.
const WINSAT_MAX: f64 = 9.9;

/// Número o None para claves CIM (equivalente a `_num_o_none`): acepta números
/// y cadenas numéricas; descarta None/bool/texto no numérico.
fn num_o_none(valor: Option<&Value>) -> Option<f64> {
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

/// Normaliza una puntuación cruda a float 0.0..=9.9 o None (equivalente a
/// `_nota_winsat`): negativos y no numéricos -> None; fuera de rango se acotan
/// (un CIM corrupto nunca rompe la UI). El 0 es válido.
fn nota_winsat(valor: Option<&Value>) -> Option<f64> {
    let n = num_o_none(valor)?;
    if n < 0.0 || !n.is_finite() {
        return None;
    }
    Some(((n.min(WINSAT_MAX) * 10.0).round()) / 10.0)
}

/// Esqueleto de puntuación sin datos (todos a null).
fn puntuacion_vacia() -> Value {
    json!({
        "general": null, "promedio": null, "cpu": null, "ram": null,
        "disco": null, "graficos": null, "juegos_3d": null, "tiempo": null,
    })
}

/// `{ok, disponible, puntuacion, error}` de la última evaluación (nunca
/// lanza; equivalente a `obtener_puntuacion_winsat`).
fn obtener_puntuacion_winsat() -> Value {
    // ps_ejecutar lanza/devuelve Err ante fallo de spawn o timeout; el
    // contrato de AAL (_run_ps) conserva stderr con rc != 0, aquí el Err ya
    // trae el mensaje legible.
    let (rc, out, err) = match api_common::ps_ejecutar(WINSAT_SCRIPT, Duration::from_secs(60)) {
        Ok(out) => (0, out, String::new()),
        Err(e) => (1, String::new(), e),
    };
    let datos = crate::diagnostico::extraer_json_lista(out.trim());
    let mut lista = crate::diagnostico::a_lista(datos.as_ref());
    let registro = if lista.is_empty() { None } else { Some(lista.remove(0)) };
    let Some(registro) = registro else {
        if rc != 0 {
            let mensaje = if err.trim().is_empty() {
                format!("PowerShell devolvió un error (código {rc})")
            } else {
                err.trim().to_string()
            };
            return json!({
                "ok": false, "disponible": false,
                "puntuacion": puntuacion_vacia(), "error": mensaje,
            });
        }
        // Consulta correcta pero sin registros: nunca se ha lanzado WinSAT.
        return json!({
            "ok": true, "disponible": false,
            "puntuacion": puntuacion_vacia(), "error": null,
        });
    };
    let notas = json!({
        "cpu": nota_winsat(registro.get("CPUScore")),
        "ram": nota_winsat(registro.get("MemoryScore")),
        "disco": nota_winsat(registro.get("DiskScore")),
        "graficos": nota_winsat(registro.get("GraphicsScore")),
        "juegos_3d": nota_winsat(registro.get("D3DScore")),
    });
    let general = nota_winsat(registro.get("WinSPRLevel"));
    // `str(registro.get("TimeTaken"))` de AAL: cadena tal cual (sin las
    // comillas que añadiría `Value::to_string` sobre un String).
    let tiempo = registro.get("TimeTaken").map(|v| match v {
        Value::String(s) => s.clone(),
        otro => otro.to_string(),
    });
    let validos: Vec<f64> = notas
        .as_object()
        .map(|o| {
            o.values()
                .filter_map(Value::as_f64)
                .filter(|v| *v > 0.0)
                .collect()
        })
        .unwrap_or_default();
    let disponible = !validos.is_empty() || general.map(|g| g > 0.0).unwrap_or(false);
    let promedio = if validos.is_empty() {
        None
    } else {
        Some((validos.iter().sum::<f64>() / validos.len() as f64 * 10.0).round() / 10.0)
    };
    let mut puntuacion = notas;
    if let Some(obj) = puntuacion.as_object_mut() {
        obj.insert("general".to_string(), match general {
            Some(g) => json!(g),
            None => Value::Null,
        });
        obj.insert("promedio".to_string(), match promedio {
            Some(p) => json!(p),
            None => Value::Null,
        });
        obj.insert("tiempo".to_string(), match tiempo {
            Some(t) => json!(t),
            None => Value::Null,
        });
    }
    json!({ "ok": true, "disponible": disponible, "puntuacion": puntuacion, "error": null })
}

/// Handler de `GET /api/sistema/winsat`: puntuaciones + estado de la tarea.
pub async fn api_winsat() -> axum::response::Response {
    let puntuacion = match api_common::bloqueante(obtener_puntuacion_winsat).await {
        Ok(v) => v,
        Err(e) => json!({
            "ok": false, "disponible": false,
            "puntuacion": puntuacion_vacia(),
            "error": format!("No se pudo consultar WinSAT: {e}"),
        }),
    };
    let tarea = estado_winsat();
    // Fusiona {ok, disponible, puntuacion, error} + admin + tarea.
    let mut respuesta = puntuacion;
    if let Some(obj) = respuesta.as_object_mut() {
        // El GET siempre responde ok:true a nivel de consulta (el ok interno
        // de la puntuación ya viene fusionado); se conserva el ok de la
        // puntuación tal cual lo entrega AAL (**obtener_puntuacion_winsat()).
        obj.insert("admin".to_string(), json!(crate::config::es_admin()));
        obj.insert("tarea".to_string(), tarea);
    }
    api_common::json_resp(respuesta)
}

// ---------------------------------------------------------------------------
// POST /api/sistema/winsat/ejecutar
// ---------------------------------------------------------------------------

/// Limpia la salida de winsat para la UI (equivalente a `_limpiar_salida`):
/// elimina bytes nulos (UTF-16LE) y colapsa saltos de línea repetidos.
fn limpiar_salida(texto: &str) -> String {
    if texto.is_empty() {
        return String::new();
    }
    let sin_nulos: String = texto.chars().filter(|c| *c != '\0').collect();
    let normalizado = sin_nulos.replace("\r\n", "\n");
    let mut lineas: Vec<&str> = Vec::new();
    let mut vacias = 0usize;
    for linea in normalizado.lines() {
        if linea.trim().is_empty() {
            vacias += 1;
            if vacias > 1 {
                continue; // colapsa >2 saltos consecutivos
            }
        } else {
            vacias = 0;
        }
        lineas.push(linea);
    }
    lineas.join("\n").trim().to_string()
}

/// Epoch de referencia para medir la duración de la tarea.
static INICIO_TAREA: Mutex<Option<Instant>> = Mutex::new(None);

/// Hilo en segundo plano: ejecuta «winsat formal» (nunca lanza; equivalente a
/// `_hilo_winsat_formal`). Actualiza WINSAT_ESTADO al empezar y al terminar.
fn hilo_winsat_formal() {
    // Marca el arranque de la tarea.
    {
        let mut guardado = WINSAT_ESTADO
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        *guardado = Some(json!({
            "activo": true,
            "inicio": ahora_epoch(),
            "fin": null,
            "duracion_s": null,
            "ok": null,
            "error": null,
            "salida": "",
        }));
    }
    *INICIO_TAREA.lock().unwrap_or_else(|e| e.into_inner()) = Some(Instant::now());

    let (rc, out, err) = std::panic::catch_unwind(|| {
        // Catálogo cerrado: sin parámetros, sin comandos arbitrarios. El
        // timeout de 30 minutos cubre sistemas lentos (AAL: timeout=1800).
        crate::red::ejecutar_proceso_publico("winsat", &["formal"], Duration::from_secs(1800))
    })
    .unwrap_or((
        1,
        String::new(),
        "El hilo de WinSAT terminó de forma inesperada".to_string(),
    ));

    let salida = limpiar_salida(&out);
    let error = limpiar_salida(&err);
    let duracion = INICIO_TAREA
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .map(|i| i.elapsed().as_secs_f64())
        .unwrap_or(0.0);
    let mut guardado = WINSAT_ESTADO
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    *guardado = Some(json!({
        "activo": false,
        "inicio": ahora_epoch() - duracion,
        "fin": ahora_epoch(),
        "duracion_s": (duracion * 10.0).round() / 10.0,
        "ok": rc == 0,
        "salida": salida,
        "error": if error.is_empty() { Value::Null } else { json!(error) },
    }));
}

/// `POST /api/sistema/winsat/ejecutar`: lanza «winsat formal» en segundo
/// plano. CSRF ya validado por el llamador (`seguridad_post`); requiere
/// administrador (403) y rechaza solapamientos (409).
pub async fn api_winsat_ejecutar(
    axum::extract::State(estado): axum::extract::State<std::sync::Arc<crate::server::EstadoServidor>>,
    headers: axum::http::HeaderMap,
    _body: String,
) -> axum::response::Response {
    if let Some(resp) = crate::server::seguridad_post(&estado, &headers) {
        return resp;
    }
    if !crate::config::es_admin() {
        return api_common::json_resp_codigo(
            403,
            json!({
                "ok": false,
                "error": "WinSAT requiere privilegios de administrador; ejecuta DSTForge como administrador",
            }),
        );
    }
    // Comprueba el solapamiento y marca el estado atómicamente (mismo patrón
    // que AAL: check + set bajo el mismo lock, sin ventana de carrera).
    {
        let mut guardado = WINSAT_ESTADO
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        let activo = guardado
            .as_ref()
            .and_then(|v| v.get("activo"))
            .and_then(Value::as_bool)
            .unwrap_or(false);
        if activo {
            return api_common::json_resp_codigo(
                409,
                json!({ "ok": false, "error": "Ya hay una evaluación WinSAT en curso" }),
            );
        }
        *guardado = Some(json!({
            "activo": true,
            "inicio": ahora_epoch(),
            "fin": null,
            "duracion_s": null,
            "ok": null,
            "error": null,
            "salida": "",
        }));
    }
    let resultado = std::thread::Builder::new()
        .name("winsat-formal".to_string())
        .stack_size(256 * 1024)
        .spawn(hilo_winsat_formal);
    if resultado.is_err() {
        // El spawn falló: revertir el estado para no dejar la tarea «activa»
        // para siempre.
        let mut guardado = WINSAT_ESTADO
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        *guardado = Some(json!({
            "activo": false,
            "inicio": null,
            "fin": null,
            "duracion_s": null,
            "ok": null,
            "error": "No se pudo iniciar la evaluación WinSAT",
            "salida": "",
        }));
        return api_common::json_resp_codigo(
            500,
            json!({ "ok": false, "error": "No se pudo iniciar la evaluación WinSAT" }),
        );
    }
    api_common::json_resp(json!({
        "ok": true,
        "mensaje": "Evaluación WinSAT iniciada en segundo plano (tarda 1–3 minutos)",
    }))
}

// ---------------------------------------------------------------------------
// Pruebas
// ---------------------------------------------------------------------------

#[cfg(test)]
mod pruebas {
    use super::*;

    #[test]
    fn nota_winsat_normaliza_y_acota() {
        assert_eq!(nota_winsat(Some(&json!(7.9))), Some(7.9));
        assert_eq!(nota_winsat(Some(&json!(0))), Some(0.0)); // 0 es válido.
        assert_eq!(nota_winsat(Some(&json!("7.9"))), Some(7.9)); // cadena numérica.
        assert_eq!(nota_winsat(Some(&json!(12.3))), Some(9.9)); // se acota al máximo.
        assert_eq!(nota_winsat(Some(&json!(-1.0))), None); // negativo -> None.
        assert_eq!(nota_winsat(Some(&json!("abc"))), None);
        assert_eq!(nota_winsat(Some(&json!(true))), None);
        assert_eq!(nota_winsat(None), None);
    }

    #[test]
    fn nota_winsat_redondea_a_un_decimal() {
        assert_eq!(nota_winsat(Some(&json!(7.94))), Some(7.9));
        assert_eq!(nota_winsat(Some(&json!(7.95))), Some(8.0));
    }

    #[test]
    fn limpiar_salida_elimina_nulos_y_colapsa_saltos() {
        let crudo = "Primera\r\n\x00\x00\r\n\r\n\r\nSegunda\r\n";
        let limpia = limpiar_salida(crudo);
        assert_eq!(limpia, "Primera\n\nSegunda");
        assert!(limpiar_salida("").is_empty());
    }

    #[test]
    fn estado_inicial_tiene_todas_las_claves() {
        let estado = estado_inicial();
        for clave in ["activo", "inicio", "fin", "duracion_s", "ok", "error", "salida", "transcurrida_s"] {
            assert!(estado.get(clave).is_some(), "falta la clave {clave}");
        }
        assert_eq!(estado["activo"], json!(false));
    }

    #[test]
    fn puntuacion_vacia_todas_a_null() {
        let p = puntuacion_vacia();
        for clave in ["general", "promedio", "cpu", "ram", "disco", "graficos", "juegos_3d", "tiempo"] {
            assert!(p[clave].is_null(), "{clave} debería ser null");
        }
    }
}