//! DSTForge v2.0.0 — preferencias de interfaz persistidas en
//! `%LOCALAPPDATA%\DSTForge\ui_prefs.json`.
//!
//! Almacena (claves `snake_case`, valores válidos estrictos):
//! ```json
//! { "idioma": "es", "posicion_pestanas": "arriba", "transparencia": true,
//!   "modo_ui": "normal", "auto_escanear": true, "bienvenida_vista": false,
//!   "minimizar_a_bandeja": false }
//! ```
//! - `idioma`: `"es"` | `"en"`
//! - `posicion_pestanas`: `"arriba"` | `"izquierda"`
//! - `transparencia`: `bool` (efecto Acrylic nativo de la ventana)
//! - `modo_ui`: `"normal"` | `"avanzado"` (última vista elegida por el usuario)
//! - `auto_escanear`: `bool` (escaneo automático al iniciar / al elevar)
//! - `bienvenida_vista`: `bool` (v2.1 I12: el banner de bienvenida ya se
//!   mostró; vive aquí para no repetirse al elevar)
//! - `minimizar_a_bandeja`: `bool` (v2.5: al cerrar la ventana, ocultarla a la
//!   bandeja en vez de terminar el proceso; `false` = comportamiento histórico)
//!
//! Los booleanos que arrancan en `true` usan `#[serde(default = "default_true")]`
//! (NUNCA `#[serde(default)]` a secas en un `bool`): un JSON antiguo sin la
//! clave `auto_escanear` (o `transparencia`) sigue siendo válido y cae en
//! `true`. La escritura es atómica y delega en la utilidad única del proyecto
//! (`api_common::escribir_json_atomico`: temporal `.{pid}.{seq}.tmp` + rename).
//! Los enums estrictos hacen que cualquier valor fuera del catálogo falle la
//! deserialización → el POST responde 400.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

/// Nombre del archivo de preferencias dentro de la carpeta de datos.
pub const ARCHIVO_UI_PREFS: &str = "ui_prefs.json";

// ---------------------------------------------------------------------------
// Enums estrictos (catálogo cerrado de valores válidos)
// ---------------------------------------------------------------------------

/// Idioma de la interfaz: solo `"es"` o `"en"`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Idioma {
    #[serde(rename = "es")]
    Es,
    #[serde(rename = "en")]
    En,
}

/// Posición de las pestañas: solo `"arriba"` (horizontal) o `"izquierda"`
/// (barra lateral vertical).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum PosicionPestanas {
    #[serde(rename = "arriba")]
    Arriba,
    #[serde(rename = "izquierda")]
    Izquierda,
}

/// Modo de interfaz: `"normal"` (simplificado) o `"avanzado"` (completo).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ModoUi {
    #[serde(rename = "normal")]
    Normal,
    #[serde(rename = "avanzado")]
    Avanzado,
}

// ---------------------------------------------------------------------------
// Defaults explícitos (Serde)
// ---------------------------------------------------------------------------

/// Default de los booleanos que arrancan en `true` (`transparencia`,
/// `auto_escanear`): un JSON antiguo sin esas claves conserva el valor nuevo.
fn default_true() -> bool {
    true
}
fn default_idioma() -> Idioma {
    Idioma::Es
}
fn default_posicion() -> PosicionPestanas {
    PosicionPestanas::Arriba
}
fn default_modo_ui() -> ModoUi {
    ModoUi::Normal
}

/// Preferencias completas de la interfaz (estructura del archivo JSON).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct UiPrefs {
    #[serde(default = "default_idioma")]
    pub idioma: Idioma,
    #[serde(default = "default_posicion")]
    pub posicion_pestanas: PosicionPestanas,
    #[serde(default = "default_true")]
    pub transparencia: bool,
    #[serde(default = "default_modo_ui")]
    pub modo_ui: ModoUi,
    #[serde(default = "default_true")]
    pub auto_escanear: bool,
    /// v2.1 (I12): el banner de bienvenida ya se mostró alguna vez. Vive en el
    /// servidor (no en localStorage) para que NO se repita al elevar a la
    /// instancia elevada (webview_admin con data_directory propio).
    #[serde(default)]
    pub bienvenida_vista: bool,
    /// v2.5: al pulsar la X de la ventana, ocultarla a la bandeja del sistema
    /// en vez de terminar el proceso. Arranca en `false` para que el
    /// comportamiento histórico no cambie hasta que el usuario lo active
    /// (opción en el popover de opciones y en Ajustes).
    #[serde(default)]
    pub minimizar_a_bandeja: bool,
}

impl Default for UiPrefs {
    fn default() -> Self {
        Self {
            idioma: Idioma::Es,
            posicion_pestanas: PosicionPestanas::Arriba,
            transparencia: true,
            modo_ui: ModoUi::Normal,
            auto_escanear: true,
            bienvenida_vista: false,
            minimizar_a_bandeja: false,
        }
    }
}

// ---------------------------------------------------------------------------
// Ruta, lectura y escritura atómica
// ---------------------------------------------------------------------------

/// Ruta de `ui_prefs.json` dentro de la carpeta de datos activa
/// (`%LOCALAPPDATA%\DSTForge`, o el override `DSTFORGE_DATA_DIR`).
pub fn ruta_ui_prefs() -> PathBuf {
    crate::config::directorio_datos().join(ARCHIVO_UI_PREFS)
}

/// Carga las preferencias desde la ruta por defecto. Nunca falla: archivo
/// ausente/corrupto/inválido → defaults explícitos.
pub fn cargar() -> UiPrefs {
    cargar_desde(&ruta_ui_prefs())
}

/// Carga las preferencias desde una ruta concreta (testeable sin tocar el
/// entorno). Nunca falla: cualquier problema de lectura/deserialización →
/// `UiPrefs::default()`.
pub fn cargar_desde(ruta: &Path) -> UiPrefs {
    std::fs::read_to_string(ruta)
        .ok()
        .and_then(|texto| serde_json::from_str::<UiPrefs>(&texto).ok())
        .unwrap_or_default()
}

/// Guarda las preferencias en la ruta por defecto (atómico).
pub fn guardar(prefs: &UiPrefs) -> std::io::Result<()> {
    guardar_en(&ruta_ui_prefs(), prefs)
}

/// Guarda `prefs` de forma atómica en `ruta` usando la utilidad única del
/// proyecto (`api_common::escribir_json_atomico`): crea el directorio padre,
/// escribe en un temporal único y renombra encima del destino. Conserva la
/// firma `Result` (el llamador la propaga o la traga, según el caso).
pub fn guardar_en(ruta: &Path, prefs: &UiPrefs) -> std::io::Result<()> {
    let texto = serde_json::to_string_pretty(prefs)
        .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e))?;
    crate::api_common::escribir_json_atomico(ruta, &texto)
}

// ---------------------------------------------------------------------------
// Actualización parcial (POST /api/ui/preferencias)
// ---------------------------------------------------------------------------

/// Fusiona `valor` (objeto JSON con cualquier subconjunto de claves válidas)
/// sobre `prefs`: SOLO se sobrescriben las claves presentes; las ausentes se
/// conservan. Cada valor presente se valida contra su catálogo estricto —
/// `idioma` ∈ {es,en}, `posicion_pestanas` ∈ {arriba,izquierda},
/// `modo_ui` ∈ {normal,avanzado}, `transparencia`/`auto_escanear`/
/// `bienvenida_vista`/`minimizar_a_bandeja` ∈ {bool} — y el primer inválido
/// (o un cuerpo que no sea objeto) produce `Err(mensaje)`
/// que el handler traduce a HTTP 400. Las claves desconocidas se ignoran.
pub fn actualizar(prefs: &mut UiPrefs, valor: &serde_json::Value) -> Result<(), String> {
    let obj = valor
        .as_object()
        .ok_or("El cuerpo debe ser un objeto JSON con claves snake_case")?;
    if let Some(v) = obj.get("idioma") {
        prefs.idioma = serde_json::from_value::<Idioma>(v.clone())
            .map_err(|_| "idioma inválido: solo se acepta «es» o «en»".to_string())?;
    }
    if let Some(v) = obj.get("posicion_pestanas") {
        prefs.posicion_pestanas =
            serde_json::from_value::<PosicionPestanas>(v.clone()).map_err(|_| {
                "posicion_pestanas inválida: solo se acepta «arriba» o «izquierda»".to_string()
            })?;
    }
    if let Some(v) = obj.get("transparencia") {
        prefs.transparencia = v
            .as_bool()
            .ok_or_else(|| "transparencia inválida: debe ser true o false".to_string())?;
    }
    if let Some(v) = obj.get("modo_ui") {
        prefs.modo_ui = serde_json::from_value::<ModoUi>(v.clone())
            .map_err(|_| "modo_ui inválido: solo se acepta «normal» o «avanzado»".to_string())?;
    }
    if let Some(v) = obj.get("auto_escanear") {
        prefs.auto_escanear = v
            .as_bool()
            .ok_or_else(|| "auto_escanear inválido: debe ser true o false".to_string())?;
    }
    if let Some(v) = obj.get("bienvenida_vista") {
        prefs.bienvenida_vista = v
            .as_bool()
            .ok_or_else(|| "bienvenida_vista inválida: debe ser true o false".to_string())?;
    }
    if let Some(v) = obj.get("minimizar_a_bandeja") {
        prefs.minimizar_a_bandeja = v
            .as_bool()
            .ok_or_else(|| "minimizar_a_bandeja inválida: debe ser true o false".to_string())?;
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// Pruebas unitarias
// ---------------------------------------------------------------------------

#[cfg(test)]
mod pruebas {
    use super::*;
    use serde_json::json;

    /// Carpeta temporal única por test (los tests corren en paralelo).
    fn carpeta_temporal(nombre: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "dstforge_ui_prefs_{nombre}_{}_{:?}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.subsec_nanos())
                .unwrap_or(0)
        ));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn defaults_explicitos_sin_archivo() {
        // Archivo ausente → defaults explícitos (no panic, no 500).
        let dir = carpeta_temporal("defaults");
        let ruta = dir.join(ARCHIVO_UI_PREFS);
        let prefs = cargar_desde(&ruta);
        assert_eq!(prefs.idioma, Idioma::Es);
        assert_eq!(prefs.posicion_pestanas, PosicionPestanas::Arriba);
        assert!(prefs.transparencia, "transparencia arranca en true");
        assert_eq!(prefs.modo_ui, ModoUi::Normal, "modo_ui arranca en normal");
        assert!(prefs.auto_escanear, "auto_escanear arranca en true");
        assert!(
            !prefs.minimizar_a_bandeja,
            "minimizar_a_bandeja arranca en false (v2.5: no cambia el comportamiento)"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn round_trip_lectura_escritura() {
        let dir = carpeta_temporal("roundtrip");
        let ruta = dir.join(ARCHIVO_UI_PREFS);
        let prefs = UiPrefs {
            idioma: Idioma::En,
            posicion_pestanas: PosicionPestanas::Izquierda,
            transparencia: false,
            modo_ui: ModoUi::Avanzado,
            auto_escanear: false,
            bienvenida_vista: true,
            minimizar_a_bandeja: true,
        };
        guardar_en(&ruta, &prefs).unwrap();
        let leido = cargar_desde(&ruta);
        assert_eq!(leido, prefs);
        // El archivo contiene exactamente las 7 claves snake_case.
        let texto = std::fs::read_to_string(&ruta).unwrap();
        let valor: serde_json::Value = serde_json::from_str(&texto).unwrap();
        let obj = valor.as_object().unwrap();
        assert!(obj.contains_key("idioma"));
        assert!(obj.contains_key("posicion_pestanas"));
        assert!(obj.contains_key("transparencia"));
        assert!(obj.contains_key("modo_ui"));
        assert!(obj.contains_key("auto_escanear"));
        assert!(obj.contains_key("bienvenida_vista"));
        assert!(obj.contains_key("minimizar_a_bandeja"));
        assert_eq!(obj.len(), 7);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn json_antiguo_sin_auto_escanear_cae_en_true() {
        // JSON heredado (sin la clave nueva `auto_escanear`): la deserialización
        // debe seguir siendo válida y la clave ausente caer en el default true.
        let dir = carpeta_temporal("antiguo");
        let ruta = dir.join(ARCHIVO_UI_PREFS);
        std::fs::write(
            &ruta,
            r#"{"idioma":"en","posicion_pestanas":"izquierda","transparencia":false,"modo_ui":"avanzado"}"#,
        )
        .unwrap();
        let prefs = cargar_desde(&ruta);
        assert!(prefs.auto_escanear, "auto_escanear ausente → true");
        assert!(!prefs.transparencia, "el resto de claves se respeta");
        assert_eq!(prefs.idioma, Idioma::En);
        assert_eq!(prefs.modo_ui, ModoUi::Avanzado);
        assert!(
            !prefs.minimizar_a_bandeja,
            "minimizar_a_bandeja ausente (JSON v2.0/v2.1) → false"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn json_corrupto_o_invalido_cae_en_defaults() {
        let dir = carpeta_temporal("corrupto");
        let ruta = dir.join(ARCHIVO_UI_PREFS);
        std::fs::write(&ruta, "{no es json").unwrap();
        assert_eq!(cargar_desde(&ruta), UiPrefs::default());
        // JSON válido pero con un valor fuera del catálogo: también defaults.
        std::fs::write(&ruta, r#"{"idioma":"fr"}"#).unwrap();
        assert_eq!(cargar_desde(&ruta), UiPrefs::default());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn actualizacion_parcial_solo_sobrescribe_presentes() {
        let mut prefs = UiPrefs::default();
        actualizar(
            &mut prefs,
            &json!({"modo_ui":"avanzado","auto_escanear":false}),
        )
        .unwrap();
        assert_eq!(prefs.modo_ui, ModoUi::Avanzado);
        assert!(!prefs.auto_escanear);
        // Demás campos intactos.
        assert_eq!(prefs.idioma, Idioma::Es);
        assert_eq!(prefs.posicion_pestanas, PosicionPestanas::Arriba);
        assert!(prefs.transparencia);
        assert!(
            !prefs.minimizar_a_bandeja,
            "ausente → se conserva el default false"
        );
        // Actualización completa posterior.
        actualizar(
            &mut prefs,
            &json!({
                "idioma":"en","posicion_pestanas":"izquierda","transparencia":false,
                "modo_ui":"normal","auto_escanear":true
            }),
        )
        .unwrap();
        assert_eq!(prefs.idioma, Idioma::En);
        assert_eq!(prefs.posicion_pestanas, PosicionPestanas::Izquierda);
        assert!(!prefs.transparencia);
        assert_eq!(prefs.modo_ui, ModoUi::Normal);
        assert!(prefs.auto_escanear);
        // Objeto vacío: no-op (todas las claves presentes se conservan).
        let antes = prefs.clone();
        actualizar(&mut prefs, &json!({})).unwrap();
        assert_eq!(prefs, antes);
        // Claves desconocidas: se ignoran sin error.
        actualizar(&mut prefs, &json!({"clave_futura":123})).unwrap();
        assert_eq!(prefs, antes);
    }

    #[test]
    fn validacion_estricta_rechaza_valores_invalidos() {
        // idioma fuera de {es,en}.
        let mut prefs = UiPrefs::default();
        assert!(actualizar(&mut prefs, &json!({"idioma":"fr"})).is_err());
        assert!(actualizar(&mut prefs, &json!({"idioma":"ES"})).is_err());
        assert!(actualizar(&mut prefs, &json!({"idioma":true})).is_err());
        assert_eq!(prefs.idioma, Idioma::Es, "el rechazo no muta el estado");
        // posicion_pestanas fuera de {arriba,izquierda}.
        assert!(actualizar(&mut prefs, &json!({"posicion_pestanas":"abajo"})).is_err());
        assert!(actualizar(&mut prefs, &json!({"posicion_pestanas":7})).is_err());
        // modo_ui fuera de {normal,avanzado}.
        assert!(actualizar(&mut prefs, &json!({"modo_ui":"expert"})).is_err());
        assert!(actualizar(&mut prefs, &json!({"modo_ui":null})).is_err());
        // booleanos estrictos.
        assert!(actualizar(&mut prefs, &json!({"transparencia":"sí"})).is_err());
        assert!(actualizar(&mut prefs, &json!({"auto_escanear":1})).is_err());
        assert!(actualizar(&mut prefs, &json!({"minimizar_a_bandeja":"sí"})).is_err());
        assert!(actualizar(&mut prefs, &json!({"minimizar_a_bandeja":1})).is_err());
        assert!(actualizar(&mut prefs, &json!({"minimizar_a_bandeja":null})).is_err());
        assert!(!prefs.minimizar_a_bandeja, "el rechazo no muta el estado");
        // Cuerpo que no es objeto.
        assert!(actualizar(&mut prefs, &json!("hola")).is_err());
        assert!(actualizar(&mut prefs, &json!([1, 2])).is_err());
        // Valores válidos aceptados (sanity).
        assert!(actualizar(&mut prefs, &json!({"idioma":"en"})).is_ok());
        assert!(actualizar(&mut prefs, &json!({"posicion_pestanas":"izquierda"})).is_ok());
        assert!(actualizar(&mut prefs, &json!({"modo_ui":"avanzado"})).is_ok());
        assert!(actualizar(&mut prefs, &json!({"transparencia":false})).is_ok());
        assert!(actualizar(&mut prefs, &json!({"auto_escanear":false})).is_ok());
        assert!(actualizar(&mut prefs, &json!({"minimizar_a_bandeja":true})).is_ok());
        assert!(prefs.minimizar_a_bandeja);
        assert!(actualizar(&mut prefs, &json!({"minimizar_a_bandeja":false})).is_ok());
        assert!(!prefs.minimizar_a_bandeja);
    }

    #[test]
    fn guardar_en_es_atomico_sin_tmp_residual() {
        let dir = carpeta_temporal("atomico");
        let ruta = dir.join(ARCHIVO_UI_PREFS);
        guardar_en(&ruta, &UiPrefs::default()).unwrap();
        assert!(ruta.is_file());
        // v2.1.1 (MEN-03): el temporal ya no es «.json.tmp» fijo, sino
        // «.{pid}.{seq}.tmp»: no debe quedar ningún residual con .tmp.
        let residuos: Vec<String> = std::fs::read_dir(&dir)
            .unwrap()
            .filter_map(|e| e.ok())
            .map(|e| e.file_name().to_string_lossy().to_string())
            .filter(|n| n.ends_with(".tmp"))
            .collect();
        assert!(residuos.is_empty(), "residuos .tmp: {residuos:?}");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
