//! DSTForge v2.2 lote 8 — instantáneas «Antes / Después» del Resumen.
//!
//! Captura en un clic el estado del sistema (espacio libre total en discos
//! fijos, RAM en reposo y elementos de inicio activos) y lo persiste en su
//! PROPIO archivo `dstforge_snapshots.json` (config::ruta_instantaneas), sin
//! tocar nunca `dstforge_history.json`. Con dos o más instantáneas el
//! frontend muestra los deltas entre ellas (espacio liberado, cambio de RAM
//! y cambio de elementos de inicio).
//!
//! Reutiliza los colectores nativos existentes (cero dependencias nuevas):
//! `scan::discos_fijos()` (GetDiskFreeSpaceExW), `procesos::memoria_sistema()`
//! (GlobalMemoryStatusEx) y `sistema::listar_inicios()`.

use axum::extract::State;
use axum::http::HeaderMap;
use axum::response::Response;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::path::Path;
use std::sync::Arc;

use crate::api_common;
use crate::config;
use crate::procesos;
use crate::scan;
use crate::server::{seguridad_post, EstadoServidor};
use crate::sistema;

/// Tope máximo de instantáneas conservadas (más recientes primero).
pub const MAX_INSTANTANEAS: usize = 20;

/// Etiqueta opcional de una instantánea: se recorta a 80 caracteres.
pub const MAX_ETIQUETA: usize = 80;

/// Instantánea del sistema en un momento dado (todo en bytes salvo `%`).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Instantanea {
    pub id: String,
    /// Marca de tiempo local `%Y-%m-%d %H:%M:%S` (api_common::marca_local).
    pub fecha: String,
    /// Etiqueta opcional del usuario (vacía por defecto, máx. 80 chars).
    pub etiqueta: String,
    pub disco_libre_bytes: u64,
    pub disco_total_bytes: u64,
    pub ram_usada_bytes: u64,
    pub ram_disponible_bytes: u64,
    pub ram_total_bytes: u64,
    pub ram_porcentaje: u64,
    pub inicio_activos: u64,
    pub inicio_total: u64,
}

/// Comparativa entre dos instantáneas (antes → después). Todos los deltas
/// son con signo: el frontend decide si mejora o empeora según la métrica.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Comparativa {
    pub antes_id: String,
    pub despues_id: String,
    pub antes_fecha: String,
    pub despues_fecha: String,
    /// `despues.disco_libre - antes.disco_libre`; positivo = MÁS espacio libre.
    pub espacio_liberado_bytes: i64,
    /// `antes.ram_usada - despues.ram_usada`; positivo = MENOS RAM usada.
    pub ram_liberada_bytes: i64,
    /// `despues.ram_porcentaje - antes.ram_porcentaje`; negativo = menor `%`.
    pub ram_porcentaje_delta: i64,
    /// `despues.inicio_activos - antes.inicio_activos`; negativo = menos activos.
    pub inicio_delta: i64,
}

/// Resta segura i64→i64 desde dos `u64` (sin desbordar en valores enormes).
fn delta_i64(despues: u64, antes: u64) -> i64 {
    (despues as i128 - antes as i128).clamp(i64::MIN as i128, i64::MAX as i128) as i64
}

/// Captura el estado actual del sistema con una etiqueta opcional.
pub fn capturar_actual(etiqueta: &str) -> Instantanea {
    let etiqueta = etiqueta.trim();
    let etiqueta: String = etiqueta.chars().take(MAX_ETIQUETA).collect();

    // Espacio libre/total sumado de todos los discos fijos (GetDiskFreeSpaceExW).
    let discos = scan::discos_fijos();
    let disco_libre_bytes: u64 = discos.iter().map(|d| d.libre).sum();
    let disco_total_bytes: u64 = discos.iter().map(|d| d.total).sum();

    // RAM en reposo (GlobalMemoryStatusEx): (total, disponible, dwMemoryLoad).
    let (ram_total, ram_disponible, ram_pct) = procesos::memoria_sistema();
    let ram_usada = ram_total.saturating_sub(ram_disponible);

    // Elementos de inicio: activos = los que NO están "deshabilitado".
    let inicios = sistema::listar_inicios();
    let inicio_total = inicios.len() as u64;
    let inicio_activos = inicios
        .iter()
        .filter(|e| e.get("estado").and_then(Value::as_str).unwrap_or("") != "deshabilitado")
        .count() as u64;

    Instantanea {
        id: uuid::Uuid::new_v4().to_string(),
        fecha: api_common::marca_local(),
        etiqueta,
        disco_libre_bytes,
        disco_total_bytes,
        ram_usada_bytes: ram_usada,
        ram_disponible_bytes: ram_disponible,
        ram_total_bytes: ram_total,
        ram_porcentaje: ram_pct,
        inicio_activos,
        inicio_total,
    }
}

/// Calcula la comparativa `antes → despues` (función pura, testeable).
pub fn calcular_comparativa(antes: &Instantanea, despues: &Instantanea) -> Comparativa {
    Comparativa {
        antes_id: antes.id.clone(),
        despues_id: despues.id.clone(),
        antes_fecha: antes.fecha.clone(),
        despues_fecha: despues.fecha.clone(),
        espacio_liberado_bytes: delta_i64(despues.disco_libre_bytes, antes.disco_libre_bytes),
        ram_liberada_bytes: delta_i64(antes.ram_usada_bytes, despues.ram_usada_bytes),
        ram_porcentaje_delta: delta_i64(despues.ram_porcentaje, antes.ram_porcentaje),
        inicio_delta: delta_i64(despues.inicio_activos, antes.inicio_activos),
    }
}

/// Compara automáticamente `lista[0]` (más reciente) contra `lista[1]` si hay
/// dos o más instantáneas; `None` si no.
pub fn comparativa_automatica(lista: &[Instantanea]) -> Option<Comparativa> {
    if lista.len() >= 2 {
        Some(calcular_comparativa(&lista[1], &lista[0]))
    } else {
        None
    }
}

/// Carga el historial desde `ruta`. Archivo ausente, ilegible o corrupto →
/// `Vec::new()` (nunca pánico ni 500).
pub fn cargar_desde(ruta: &Path) -> Vec<Instantanea> {
    std::fs::read_to_string(ruta)
        .ok()
        .and_then(|texto| serde_json::from_str::<Vec<Instantanea>>(&texto).ok())
        .unwrap_or_default()
}

/// Guarda `lista` en `ruta` de forma atómica (tmp+rename vía
/// sistema::escribir_json_atomico), recortando al tope de 20 entradas
/// (más recientes primero: se conserva el prefijo de la lista).
pub fn guardar_en(ruta: &Path, lista: &[Instantanea]) -> Result<(), String> {
    let recortada: &[Instantanea] = if lista.len() > MAX_INSTANTANEAS {
        &lista[..MAX_INSTANTANEAS]
    } else {
        lista
    };
    let valor = serde_json::to_value(recortada).map_err(|e| format!("serializar: {e}"))?;
    if sistema::escribir_json_atomico(ruta, &valor) {
        Ok(())
    } else {
        Err(format!("no se pudo escribir {}", ruta.display()))
    }
}

// ---------------------------------------------------------------------------
// Handlers Axum
// ---------------------------------------------------------------------------

/// `GET /api/instantaneas`: `{ok: true, instantaneas, comparativa}`. La
/// comparativa compara la más reciente `[0]` contra la anterior `[1]` si hay
/// dos o más; si no, `null`. Archivo ausente/corrupto → `[]` (nunca 500).
pub async fn api_listar() -> Response {
    let instantaneas = cargar_desde(&config::ruta_instantaneas());
    let comparativa = comparativa_automatica(&instantaneas);
    api_common::json_resp(json!({
        "ok": true,
        "instantaneas": instantaneas,
        "comparativa": comparativa,
    }))
}

/// `POST /api/instantaneas` `{etiqueta?}`: captura el estado actual (en hilo
/// bloqueante), lo inserta al frente del historial (tope 20) y persiste
/// atómicamente. Si la escritura falla → 500 con código estructurado
/// `instantanea_error_guardar` (i18n del frontend vía `be_…`).
pub async fn api_capturar(
    State(estado): State<Arc<EstadoServidor>>,
    headers: HeaderMap,
    body: String,
) -> Response {
    if let Some(denegada) = seguridad_post(&estado, &headers) {
        return denegada;
    }
    let cuerpo = api_common::cuerpo_json(&body);
    let etiqueta = cuerpo
        .get("etiqueta")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();

    let instantanea = match api_common::bloqueante(move || capturar_actual(&etiqueta)).await {
        Ok(inst) => inst,
        Err(mensaje) => {
            // Un único código estructurado para todo fallo de esta ruta
            // (captura o escritura), igual que el contrato del lote 8.
            return api_common::json_error_codigo_params(
                500,
                "instantanea_error_guardar",
                &mensaje,
                json!({ "detalle": mensaje }),
            );
        }
    };

    let ruta = config::ruta_instantaneas();
    let mut lista = cargar_desde(&ruta);
    lista.insert(0, instantanea.clone());
    lista.truncate(MAX_INSTANTANEAS);
    if let Err(mensaje) = guardar_en(&ruta, &lista) {
        return api_common::json_error_codigo_params(
            500,
            "instantanea_error_guardar",
            &mensaje,
            json!({ "detalle": mensaje }),
        );
    }

    let comparativa = comparativa_automatica(&lista);
    api_common::json_resp(json!({
        "ok": true,
        "instantanea": instantanea,
        "instantaneas": lista,
        "comparativa": comparativa,
    }))
}

/// `POST /api/instantaneas/limpiar`: vacía el historial de forma atómica.
/// Si la escritura falla → 500 con `instantanea_error_guardar`.
pub async fn api_limpiar(
    State(estado): State<Arc<EstadoServidor>>,
    headers: HeaderMap,
    body: String,
) -> Response {
    if let Some(denegada) = seguridad_post(&estado, &headers) {
        return denegada;
    }
    let _ = body; // el cuerpo se acepta y se ignora (tolerante)
    if let Err(mensaje) = guardar_en(&config::ruta_instantaneas(), &[]) {
        return api_common::json_error_codigo_params(
            500,
            "instantanea_error_guardar",
            &mensaje,
            json!({ "detalle": mensaje }),
        );
    }
    api_common::json_resp(json!({
        "ok": true,
        "instantaneas": [],
        "comparativa": null,
    }))
}

// ---------------------------------------------------------------------------
// Pruebas nativas (funciones puras + persistencia en temp, sin %LOCALAPPDATA%)
// ---------------------------------------------------------------------------

#[cfg(test)]
mod pruebas {
    use super::*;

    fn inst(id: &str, libre: u64, ram_usada: u64, ram_pct: u64, inicios: u64) -> Instantanea {
        Instantanea {
            id: id.to_string(),
            fecha: "2026-01-01 00:00:00".to_string(),
            etiqueta: String::new(),
            disco_libre_bytes: libre,
            disco_total_bytes: libre + 1000,
            ram_usada_bytes: ram_usada,
            ram_disponible_bytes: 0,
            ram_total_bytes: ram_usada,
            ram_porcentaje: ram_pct,
            inicio_activos: inicios,
            inicio_total: inicios + 5,
        }
    }

    #[test]
    fn comparativa_signos_exactos_en_mejora_regresion_y_cero() {
        let antes = inst("a", 500, 8000, 80, 10);
        // Mejora: más espacio libre, menos RAM usada y menos % → signos
        // esperados: espacio +, RAM liberada +, % delta −, inicios 0.
        let despues = inst("b", 700, 6000, 60, 10);
        let c = calcular_comparativa(&antes, &despues);
        assert_eq!(c.espacio_liberado_bytes, 200);
        assert_eq!(c.ram_liberada_bytes, 2000);
        assert_eq!(c.ram_porcentaje_delta, -20);
        assert_eq!(c.inicio_delta, 0);
        assert_eq!(c.antes_id, "a");
        assert_eq!(c.despues_id, "b");

        // Regresión: menos espacio libre, más RAM usada y más %, más inicios.
        let antes2 = inst("c", 900, 4000, 40, 5);
        let despues2 = inst("d", 600, 7000, 75, 8);
        let r = calcular_comparativa(&antes2, &despues2);
        assert_eq!(r.espacio_liberado_bytes, -300);
        assert_eq!(r.ram_liberada_bytes, -3000);
        assert_eq!(r.ram_porcentaje_delta, 35);
        assert_eq!(r.inicio_delta, 3);

        // Delta cero en las cuatro métricas.
        let cero = calcular_comparativa(&antes, &antes);
        assert_eq!(cero.espacio_liberado_bytes, 0);
        assert_eq!(cero.ram_liberada_bytes, 0);
        assert_eq!(cero.ram_porcentaje_delta, 0);
        assert_eq!(cero.inicio_delta, 0);
    }

    #[test]
    fn comparativa_automatica_usa_primera_contra_segunda() {
        let a = inst("vieja", 500, 8000, 80, 10);
        let b = inst("nueva", 700, 6000, 60, 9);
        assert!(comparativa_automatica(&[a.clone()]).is_none());
        assert!(comparativa_automatica(&[]).is_none());
        // lista[0] = más reciente → despues = nueva, antes = vieja.
        let c = comparativa_automatica(&[b.clone(), a.clone()]).unwrap();
        assert_eq!(c.antes_id, "vieja");
        assert_eq!(c.despues_id, "nueva");
        assert_eq!(c.espacio_liberado_bytes, 200);
        assert_eq!(c.inicio_delta, -1);
    }

    #[test]
    fn persistencia_ausente_corrupto_roundtrip_y_recorte() {
        let dir = std::env::temp_dir();
        let ruta = dir.join("dstforge_snapshots_test_lote8.json");
        let _ = std::fs::remove_file(&ruta);

        // Archivo inexistente → vacío (nunca pánico).
        assert!(cargar_desde(&ruta).is_empty());

        // Archivo corrupto → vacío.
        std::fs::write(&ruta, b"{esto no es json").unwrap();
        assert!(cargar_desde(&ruta).is_empty());

        // Roundtrip guardar + lectura.
        let original = vec![
            inst("x1", 700, 6000, 60, 9),
            inst("x2", 500, 8000, 80, 10),
        ];
        guardar_en(&ruta, &original).expect("guardar_en debe escribir");
        let leidas = cargar_desde(&ruta);
        assert_eq!(leidas.len(), 2);
        assert_eq!(leidas[0].id, "x1");
        assert_eq!(leidas[1].id, "x2");
        assert_eq!(leidas[0].disco_libre_bytes, 700);
        assert_eq!(leidas[0].ram_porcentaje, 60);

        // Recorte automático al tope de 20 (más recientes primero).
        let muchas: Vec<Instantanea> = (0..25)
            .map(|i| inst(&format!("y{i}"), 100 + i as u64, 5000, 50, 5))
            .collect();
        guardar_en(&ruta, &muchas).expect("guardar_en debe escribir 20");
        let recortadas = cargar_desde(&ruta);
        assert_eq!(recortadas.len(), MAX_INSTANTANEAS);
        assert_eq!(recortadas[0].id, "y0");
        assert_eq!(recortadas[19].id, "y19");

        // Vaciar (limpiar) deja el historial en cero.
        guardar_en(&ruta, &[]).expect("guardar_en debe vaciar");
        assert!(cargar_desde(&ruta).is_empty());

        let _ = std::fs::remove_file(&ruta);
    }
}