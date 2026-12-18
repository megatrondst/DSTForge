//! DSTForge v2.0.0 — Bloque 3A: lectura nativa de los sensores SMART de unidades
//! NVMe (solo Windows) + salud de discos físicos (`GET /api/sistema/discos`).
//!
//! Réplica en Rust de `core/nvme_smart.py` y de `_salud_discos` /
//! `_normalizar_discos` / `_completar_smart_nvme` de `core/sistema.py`:
//! lectura de STRICTA solo lectura de la página de log «SMART / Health
//! Information» (Log Page ID 0x02, 512 bytes) de una unidad NVMe a través de
//! la API Win32, sin dependencias externas:
//!
//!     CreateFileW("\\\\.\\PhysicalDriveN", GENERIC_READ, FILE_SHARE_READ|WRITE)
//!     DeviceIoControl(IOCTL_STORAGE_QUERY_PROPERTY = 0x2D1400, ...)
//!
//! El IOCTL se envía con PropertyId = 49 (StorageAdapterProtocolSpecificProperty)
//! y, si falla, PropertyId = 50 (StorageDeviceProtocolSpecificProperty), con:
//!
//!     QueryType                   = 0  (PropertyStandardQuery)
//!     ProtocolType                = 3  (ProtocolTypeNvme)
//!     DataType                    = 2  (NVMeDataTypeLogPage)
//!     ProtocolDataRequestValue    = 0x02 (SMART / Health)
//!     ProtocolDataRequestSubValue = 0 (respaldo 0xFFFFFFFF)
//!     ProtocolDataLength          = 512
//!
//! El buffer de consulta es ÚNICO de entrada/salida (METHOD_BUFFERED): los dos
//! enums de STORAGE_PROPERTY_QUERY ocupan 8 bytes y STORAGE_PROTOCOL_SPECIFIC_DATA
//! (40 B) empieza justo en AdditionalParameters; la página de log se pide detrás.
//! El tamaño del buffer se calcula con `offset_of!` (NUNCA con
//! `size_of::<ConsultaPropiedad>()`, que incluiría 3 bytes de relleno y
//! corrompería `ProtocolDataOffset`).
//!
//! Accesos: se prefiere GENERIC_READ; solo si el controlador lo rechaza se
//! reintenta con GENERIC_READ|GENERIC_WRITE (algunos drivers exigen escritura en
//! el handle para el passthrough de consulta). NUNCA se emite ningún comando de
//! escritura hacia el disco: el único flujo es una consulta estándar y el buffer
//! de salida lo rellena el controlador. El handle se cierra siempre (RAII +
//! `CloseHandle` en `Drop`).
//!
//! Offsets estándar de la página SMART / Health (NVMe Base Spec, 0-based):
//!
//!          0     Critical Warning (bitmask de alertas críticas; 0 = sin alertas)
//!          1..2  Composite Temperature (uint16 LE, Kelvin; °C = valor - 273)
//!          3     Available Spare (%)
//!          5     Percentage Used (%)  (u8: puede superar 100 hasta 255)
//!         32..47 Data Units Read (uint128 LE; 1 unidad = 512 000 bytes)
//!         48..63 Data Units Written (uint128 LE; 1 unidad = 512 000 bytes)
//!        112..127 Power Cycles (uint128 LE)
//!        128..143 Power On Hours (uint128 LE)
//!        144..159 Unsafe Shutdowns (uint128 LE)
//!        160..175 Media and Data Integrity Errors (uint128 LE)
//!        192..195 Warning Composite Temperature Time (uint32 LE, minutos)
//!        196..199 Critical Composite Temperature Time (uint32 LE, minutos)
//!
//! Ante cualquier fallo (sin privilegios, controlador que no responde al IOCTL,
//! datos inesperados) `leer_smart_nvme` devuelve None limpiamente: nunca entra
//! en pánico, para que el llamador pueda conservar los datos de CIM.

use crate::api_common;
use serde_json::{json, Value};
use std::time::Duration;

// ---------------------------------------------------------------------------
// Constantes Win32 (winioctl.h / ntddstor.h / nvme spec)
// ---------------------------------------------------------------------------

/// CTL_CODE(IOCTL_STORAGE_BASE, 0x500, METHOD_BUFFERED, FILE_ANY_ACCESS)
const IOCTL_STORAGE_QUERY_PROPERTY: u32 = 0x002D_1400;

/// Propiedades protocol-specific de la consulta (winioctl.h).
const STORAGE_ADAPTER_PROTOCOL_SPECIFIC_PROPERTY: u32 = 49;
const STORAGE_DEVICE_PROTOCOL_SPECIFIC_PROPERTY: u32 = 50;
const PROPERTY_STANDARD_QUERY: u32 = 0;

/// Protocolo y tipo de dato NVMe (STORAGE_PROTOCOL_TYPE / _NVME_DATA_TYPE).
const PROTOCOL_TYPE_NVME: u32 = 3;
const NVME_DATA_TYPE_LOG_PAGE: u32 = 2;

/// Log page «SMART / Health Information» de la NVMe Base Spec.
const NVME_LOG_PAGE_SMART_HEALTH: u32 = 0x02;
const TAM_LOG_PAGINA: usize = 512;

/// Accesos de CreateFileW (winbase.h). GENERIC_READ primero; GENERIC_WRITE solo
/// como reintento exigido por algunos controladores (el IOCTL sigue siendo de
/// solo consulta: jamás se escribe nada en el disco). Los valores de
/// FILE_SHARE/OPEN_EXISTING/atributos los aporta el crate `windows` como
/// newtypes (`FILE_SHARE_MODE` etc.); aquí sólo se definen las banderas de
/// acceso, que CreateFileW recibe como `u32` crudo.
const GENERIC_READ: u32 = 0x8000_0000;
const GENERIC_WRITE: u32 = 0x4000_0000;

// ---------------------------------------------------------------------------
// Estructuras del buffer de consulta (layout verificable en tiempo de compile)
// ---------------------------------------------------------------------------

/// STORAGE_PROTOCOL_SPECIFIC_DATA: 10 DWORD = 40 bytes. En la consulta se
/// coloca en AdditionalParameters; el controlador lo devuelve eco (con
/// ProtocolDataOffset/ProtocolDataLength válidos) en el descriptor.
#[repr(C)]
#[derive(Default, Clone, Copy)]
struct DatosEspecificos {
    protocolo: u32,
    tipo_dato: u32,
    valor_peticion: u32,
    sub_valor_peticion: u32,
    offset_datos: u32,
    longitud_datos: u32,
    fijo_retorno: u32,
    sub_valor2: u32,
    sub_valor3: u32,
    sub_valor4: u32,
}

/// STORAGE_PROPERTY_QUERY: PropertyId/QueryType son enums (DWORD) y
/// AdditionalParameters empieza en el offset 8 (2 x sizeof(DWORD)). Se usa SOLO
/// como referencia de layout: `offset_of!(ConsultaPropiedad,
/// parametros_adicionales)` alimenta la fórmula del buffer.
#[repr(C)]
#[derive(Default, Clone, Copy)]
struct ConsultaPropiedad {
    propiedad: u32,
    tipo_consulta: u32,
    parametros_adicionales: [u8; 1],
}

/// Buffer único de entrada/salida del IOCTL (METHOD_BUFFERED):
///
///     offset 0   PropertyId (DWORD)            \\ ConsultaPropiedad
///     offset 4   QueryType (DWORD)            /
///     offset 8   DatosEspecificos (40 B) — empieza en AdditionalParameters
///     offset 48  página de log (512 B), la rellena el controlador
#[repr(C)]
struct BufferConsulta {
    propiedad: u32,
    tipo_consulta: u32,
    especifica: DatosEspecificos,
    pagina: [u8; TAM_LOG_PAGINA],
}

/// Tamaño del buffer según la fórmula obligada: offset de
/// AdditionalParameters (8) + sizeof(DatosEspecificos) (40) + la página (512)
/// = 560. NO se usa `size_of::<ConsultaPropiedad>()` (12 por el relleno):
/// desplazaría los datos específicos 4 bytes y corromería la petición.
const TAM_CONSULTA: usize = std::mem::offset_of!(ConsultaPropiedad, parametros_adicionales)
    + std::mem::size_of::<DatosEspecificos>()
    + TAM_LOG_PAGINA;

const _: () = assert!(std::mem::size_of::<ConsultaPropiedad>() == 12);
const _: () = assert!(std::mem::offset_of!(ConsultaPropiedad, parametros_adicionales) == 8);
const _: () = assert!(std::mem::size_of::<DatosEspecificos>() == 40);
const _: () = assert!(std::mem::size_of::<BufferConsulta>() == TAM_CONSULTA);
const _: () = assert!(std::mem::offset_of!(BufferConsulta, pagina) == 48);

// ---------------------------------------------------------------------------
// Handle RAII del dispositivo
// ---------------------------------------------------------------------------

/// HANDLE RAII de `\\.\PhysicalDriveN`: garantiza `CloseHandle` ante retornos
/// tempranos y pánicos (nunca se filtran handles de dispositivos; mismo patrón
/// que `HandleBusqueda` de scan.rs).
struct ManejadorDispositivo(windows::Win32::Foundation::HANDLE);

impl Drop for ManejadorDispositivo {
    fn drop(&mut self) {
        // SAFETY: el handle lo produjo `CreateFileW` en esta pila y todavía es
        // válido; cada handle se cierra una sola vez, en su drop.
        let _ = unsafe { windows::Win32::Foundation::CloseHandle(self.0) };
    }
}

/// Abre `\\.\PhysicalDriveN` con `acceso`. None ante cualquier fallo de Win32
/// (acceso denegado sin elevación, ruta inexistente...): nunca entra en pánico.
fn abrir_dispositivo(ruta: &str, acceso: u32) -> Option<ManejadorDispositivo> {
    use windows::Win32::Storage::FileSystem::{
        CreateFileW, FILE_ATTRIBUTE_NORMAL, FILE_SHARE_READ, FILE_SHARE_WRITE, OPEN_EXISTING,
    };

    let ruta_ancha: Vec<u16> = ruta.encode_utf16().chain(std::iter::once(0)).collect();
    // SAFETY: `ruta_ancha` es un PCWSTR válido y terminado en NUL; los
    // constantes de acceso/compartición son los de winbase.h; el handle de
    // plantilla nulo es válido para CreateFileW.
    let res = unsafe {
        CreateFileW(
            windows::core::PCWSTR(ruta_ancha.as_ptr()),
            acceso,
            FILE_SHARE_READ | FILE_SHARE_WRITE,
            None,
            OPEN_EXISTING,
            FILE_ATTRIBUTE_NORMAL,
            windows::Win32::Foundation::HANDLE::default(),
        )
    };
    res.ok().map(ManejadorDispositivo)
}

// ---------------------------------------------------------------------------
// Consulta IOCTL
// ---------------------------------------------------------------------------

/// Un intento de IOCTL_STORAGE_QUERY_PROPERTY. Devuelve la página de 512 bytes
/// o None. Nunca entra en pánico.
///
/// El mismo buffer sirve de entrada y de salida (METHOD_BUFFERED): el
/// controlador escribe el descriptor (STORAGE_PROTOCOL_DATA_DESCRIPTOR) y la
/// página de log en él.
fn intentar_consulta(manejador: &ManejadorDispositivo, propiedad: u32, sub_valor: u32) -> Option<[u8; TAM_LOG_PAGINA]> {
    use windows::Win32::System::IO::DeviceIoControl;

    let mut buffer = BufferConsulta {
        propiedad,
        tipo_consulta: PROPERTY_STANDARD_QUERY,
        especifica: DatosEspecificos {
            protocolo: PROTOCOL_TYPE_NVME,
            tipo_dato: NVME_DATA_TYPE_LOG_PAGE,
            valor_peticion: NVME_LOG_PAGE_SMART_HEALTH,
            sub_valor_peticion: sub_valor,
            // Offset típico de los datos: justo después de la estructura
            // específica (sizeof = 40). El controlador lo devuelve eco.
            offset_datos: std::mem::size_of::<DatosEspecificos>() as u32,
            longitud_datos: TAM_LOG_PAGINA as u32,
            ..DatosEspecificos::default()
        },
        pagina: [0; TAM_LOG_PAGINA],
    };
    let mut devuelto: u32 = 0;
    // SAFETY: buffer y sus punteros son válidos durante la llamada; el IOCTL es
    // de solo consulta (el controlador rellena el buffer de salida).
    let res = unsafe {
        DeviceIoControl(
            manejador.0,
            IOCTL_STORAGE_QUERY_PROPERTY,
            Some(std::ptr::addr_of!(buffer) as *const std::ffi::c_void),
            TAM_CONSULTA as u32,
            Some(std::ptr::addr_of_mut!(buffer) as *mut std::ffi::c_void),
            TAM_CONSULTA as u32,
            Some(&mut devuelto),
            None,
        )
    };
    if res.is_err() {
        return None;
    }
    // Descriptor devuelto: la página empieza en ProtocolDataOffset medido
    // desde el inicio de DatosEspecificos (offset 8 del buffer).
    let offset = buffer.especifica.offset_datos as usize;
    let offset = if offset < std::mem::size_of::<DatosEspecificos>() {
        // Controladores que no rellenan el offset: los datos van justo tras la
        // estructura específica (offset típico).
        std::mem::size_of::<DatosEspecificos>()
    } else {
        offset
    };
    let base = std::mem::offset_of!(BufferConsulta, especifica) + offset;
    if base + TAM_LOG_PAGINA > TAM_CONSULTA {
        return None; // offset fuera del buffer: respuesta inesperada
    }
    if (devuelto as usize) < base + TAM_LOG_PAGINA {
        return None; // el controlador no devolvió la página completa
    }
    let mut pagina = [0u8; TAM_LOG_PAGINA];
    pagina.copy_from_slice(&buffer.pagina[..]);
    Some(pagina)
}

/// Prueba las variantes del IOCTL hasta obtener la página de 512 bytes.
///
/// Orden: PropertyId 49 (adaptador) y 50 (disco/namespace), con
/// ProtocolDataRequestSubValue 0 y, si el controlador lo requiere, el respaldo
/// 0xFFFFFFFF. Devuelve None si todas fallan. Nunca entra en pánico.
fn consultar_log_pagina(manejador: &ManejadorDispositivo) -> Option<[u8; TAM_LOG_PAGINA]> {
    for propiedad in [
        STORAGE_ADAPTER_PROTOCOL_SPECIFIC_PROPERTY,
        STORAGE_DEVICE_PROTOCOL_SPECIFIC_PROPERTY,
    ] {
        for sub_valor in [0u32, 0xFFFF_FFFF] {
            if let Some(pagina) = intentar_consulta(manejador, propiedad, sub_valor) {
                return Some(pagina);
            }
        }
    }
    None
}

// ---------------------------------------------------------------------------
// Parseo puro de la página SMART / Health
// ---------------------------------------------------------------------------

/// Entero de 128 bits little-endian en `pagina[offset..offset+16]`.
fn uint128(pagina: &[u8], offset: usize) -> u128 {
    let bajo = u64::from_le_bytes(pagina[offset..offset + 8].try_into().unwrap());
    let alto = u64::from_le_bytes(pagina[offset + 8..offset + 16].try_into().unwrap());
    bajo as u128 + ((alto as u128) << 64)
}

/// Convierte un contador u128 a JSON: entero si cabe en u64, float si no
/// (serde_json no soporta u128 nativo; los consumidores JS son f64 de todos
/// modos y un contador de esta magnitud ya excede la precisión exacta).
fn valor_u128(v: u128) -> Value {
    if v <= u64::MAX as u128 {
        json!(v as u64)
    } else {
        json!(v as f64)
    }
}

/// Unidades de 512 000 bytes -> TB decimales con 2 decimales.
fn unidades_a_tb(unidades: u128) -> f64 {
    let tb = (unidades as f64) * 512_000.0 / 1e12;
    (tb * 100.0).round() / 100.0
}

/// Extrae las métricas de una página SMART / Health de 512 bytes.
///
/// `pagina` es el bloque binario crudo de la página de log 0x02. Devuelve un
/// Value con las claves del contrato JSON de DSTForge (`temperatura_c`,
/// `desgaste_pct`, `repuesto_disponible_pct`, `tbw_tb`, `ciclos_encendido`,
/// `horas_encendido`, `errores_medios`, `critical_warning`, `tbr_tb`,
/// `tiempo_temp_aviso_min`, `tiempo_temp_critica_min`). None si la página no
/// tiene al menos 512 bytes. Nunca entra en pánico.
pub fn parsear_pagina_smart(pagina: &[u8]) -> Option<Value> {
    if pagina.len() < TAM_LOG_PAGINA {
        return None;
    }
    // Composite Temperature: uint16 LE en Kelvin (bytes 1..2).
    let kelvin = u16::from_le_bytes([pagina[1], pagina[2]]) as i32;
    let celsius = kelvin - 273;
    let temperatura = if (-20..=120).contains(&celsius) {
        Some(celsius as f64)
    } else {
        None
    };
    Some(json!({
        "temperatura_c": temperatura,
        "desgaste_pct": pagina[5] as f64,
        "repuesto_disponible_pct": pagina[3] as f64,
        "tbw_tb": unidades_a_tb(uint128(pagina, 48)),
        "ciclos_encendido": valor_u128(uint128(pagina, 112)),
        "horas_encendido": valor_u128(uint128(pagina, 128)),
        "errores_medios": valor_u128(uint128(pagina, 160)),
        "critical_warning": pagina[0],
        "tbr_tb": unidades_a_tb(uint128(pagina, 32)),
        "tiempo_temp_aviso_min": u32::from_le_bytes([pagina[192], pagina[193], pagina[194], pagina[195]]),
        "tiempo_temp_critica_min": u32::from_le_bytes([pagina[196], pagina[197], pagina[198], pagina[199]]),
    }))
}

/// Lee la página SMART / Health (0x02) de `\\.\PhysicalDrive{device_id}`.
///
/// Devuelve el dict de `parsear_pagina_smart` o None si algo falla (sin
/// privilegios de administrador, apertura denegada, controlador que no responde
/// al IOCTL, datos inesperados). Nunca entra en pánico y el handle del
/// dispositivo se cierra siempre (RAII + CloseHandle en Drop).
pub fn leer_smart_nvme(device_id: i64) -> Option<Value> {
    if device_id < 0 {
        return None;
    }
    let ruta = format!("\\\\.\\PhysicalDrive{device_id}");
    // Se prefiere GENERIC_READ; si el controlador lo rechaza (algunos drivers
    // exigen el bit de escritura en el handle para el passthrough de consulta)
    // se reintenta con GENERIC_READ|GENERIC_WRITE. Jamás se escribe en el disco.
    let manejador = abrir_dispositivo(&ruta, GENERIC_READ)
        .or_else(|| abrir_dispositivo(&ruta, GENERIC_READ | GENERIC_WRITE))?;
    let pagina = consultar_log_pagina(&manejador)?;
    parsear_pagina_smart(&pagina)
}

// ---------------------------------------------------------------------------
// Normalización de discos (equivalente a core/sistema.py)
// ---------------------------------------------------------------------------

/// Número o None (equivalente a `_num_o_none`): None/bool -> None; cadena
/// vacía -> None; cadena numérica o número -> float (0 se conserva como 0.0).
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

/// DeviceId de Get-PhysicalDisk a i64 o None (equivalente a
/// `_device_id_o_none`): solo acepta enteros no negativos (el índice de
/// `\\.\PhysicalDriveN`); valores ausentes o negativos quedan en None (el disco
/// se lista igualmente, simplemente no se le consulta el lector NVMe nativo).
fn device_id_o_none(valor: Option<&Value>) -> Option<i64> {
    match valor? {
        Value::Number(n) if n.is_i64() => {
            let n = n.as_i64()?;
            if n >= 0 {
                Some(n)
            } else {
                None
            }
        }
        _ => None,
    }
}

/// Normaliza el valor de LETTERS (Get-Partition) a ["C:", "D:", ...]
/// (equivalente a `_letras_normalizadas`): acepta cadena única o lista; letras
/// mayúsculas con dos puntos, ordenadas y sin duplicados; elementos
/// irreconocibles se ignoran; si falta el dato devuelve [].
fn letras_normalizadas(valor: Option<&Value>) -> Vec<String> {
    let mut letras = std::collections::BTreeSet::new();
    let items: Vec<&Value> = match valor {
        Some(Value::Array(lista)) => lista.iter().collect(),
        Some(s @ Value::String(_)) => vec![s],
        _ => Vec::new(),
    };
    for item in items {
        let s = match item {
            Value::String(s) => s.clone(),
            Value::Number(n) => n.to_string(),
            _ => continue,
        };
        let s = s.trim().to_uppercase();
        let Some(first) = s.chars().next() else { continue };
        if first.is_ascii_alphabetic() {
            letras.insert(format!("{first}:"));
        }
    }
    letras.into_iter().collect()
}

/// Normaliza dicts crudos de Get-PhysicalDisk al contrato JSON del frontend
/// (equivalente a `_normalizar_discos`). Las claves de salida son las que
/// consume static/app.js (discoCardHtml); las claves del lector NVMe nativo y
/// `fuente_smart` nacen en None aquí: `completar_smart_nvme` las rellena solo
/// para los discos NVMe con privilegios de administrador y DeviceId numérico.
fn normalizar_discos(crudos: &[Value]) -> Vec<Value> {
    let mut discos = Vec::new();
    for d in crudos {
        let tipo_crudo = d.get("TYPE").and_then(Value::as_str).unwrap_or("");
        let bus = d.get("BUS").and_then(Value::as_str).unwrap_or("").trim().to_string();
        let mut tipo = tipo_crudo.trim().to_string();
        if format!("{tipo} {bus}").to_lowercase().contains("nvme") {
            tipo = "NVMe".to_string();
        } else if tipo.is_empty() {
            tipo = "Desconocido".to_string();
        }
        let tam = d
            .get("SIZE")
            .and_then(|v| v.as_i64().or_else(|| v.as_f64().map(|f| f as i64)))
            .filter(|t| *t != 0);
        let gb = tam.map(|t| (t as f64 / 1024f64.powi(3) * 10.0).round() / 10.0);
        let desgaste = num_o_none(d.get("WEAR"));
        let vida_util = desgaste.map(|w| ((100.0f64 - w).max(0.0) * 10.0).round() / 10.0);
        let texto_o_none = |clave: &str| {
            let s = d.get(clave).and_then(Value::as_str).unwrap_or("").trim();
            if s.is_empty() {
                None
            } else {
                Some(s.to_string())
            }
        };
        discos.push(json!({
            "modelo": texto_o_none("NAME").unwrap_or_else(|| "Desconocido".to_string()),
            "tipo": tipo,
            "bus": if bus.is_empty() { Value::Null } else { json!(bus) },
            "bytes": tam,
            "gb": gb,
            "salud": texto_o_none("HEALTH"),
            "operativo": texto_o_none("OPS"),
            "letras": letras_normalizadas(d.get("LETTERS")),
            "temperatura_c": num_o_none(d.get("TEMP")),
            "desgaste_pct": desgaste,
            "vida_util_pct": vida_util,
            "horas_encendido": num_o_none(d.get("HOURS")),
            "errores_lectura": num_o_none(d.get("RE")),
            "errores_lectura_corregidos": num_o_none(d.get("REC")),
            "errores_escritura": num_o_none(d.get("WE")),
            "errores_escritura_corregidos": num_o_none(d.get("WEC")),
            "device_id": device_id_o_none(d.get("DEVID")),
            "repuesto_disponible_pct": Value::Null,
            "tbw_tb": Value::Null,
            "ciclos_encendido": Value::Null,
            "errores_medios": Value::Null,
            "critical_warning": Value::Null,
            "tbr_tb": Value::Null,
            "tiempo_temp_aviso_min": Value::Null,
            "tiempo_temp_critica_min": Value::Null,
            "fuente_smart": Value::Null,
        }));
    }
    discos
}

/// Claves de CIM (Get-StorageReliabilityCounter) que cuentan como «dato
/// traído» para asignar `fuente_smart`. El 0 es dato válido (nunca «ausente»):
/// solo None indica sensor ausente.
const CIM_SMART_CLAVES: [&str; 7] = [
    "temperatura_c",
    "desgaste_pct",
    "horas_encendido",
    "errores_lectura",
    "errores_lectura_corregidos",
    "errores_escritura",
    "errores_escritura_corregidos",
];

/// Claves que puede aportar el lector NVMe nativo. Las primeras cuatro solapan
/// con CIM y solo se rellenan si CIM no las trajo; las demás son exclusivas del
/// lector nativo.
const NVME_SMART_CLAVES: [&str; 11] = [
    "temperatura_c",
    "desgaste_pct",
    "horas_encendido",
    "repuesto_disponible_pct",
    "tbw_tb",
    "ciclos_encendido",
    "errores_medios",
    "critical_warning",
    "tbr_tb",
    "tiempo_temp_aviso_min",
    "tiempo_temp_critica_min",
];

/// ¿Algún objeto trae alguna de `claves` con valor no nulo? (el 0 cuenta
/// como dato traído; solo None/ausente indica sensor ausente).
fn trae_alguna(obj: Option<&serde_json::Map<String, Value>>, claves: &[&str]) -> bool {
    obj.map(|o| {
        claves
            .iter()
            .any(|k| o.get(*k).map(|v| !v.is_null()).unwrap_or(false))
    })
    .unwrap_or(false)
}

/// Completa las métricas de un disco con la lectura nativa NVMe (equivalente a
/// `_fusionar_smart_nvme`).
///
/// Reglas estrictas de conservación del 0: un 0 traído por CIM (desgaste 0 %,
/// 0 errores) o por el lector nativo (0 ciclos, 0 TB escritos) es un dato
/// válido — solo se rellena lo que está en None (sensor ausente). CIM manda
/// sobre lo que ya traía; el lector nativo cubre los huecos y las claves
/// exclusivas (TBW, repuesto, ciclos, errores de medios).
///
/// Asigna `fuente_smart`: «Mixto» si ambas fuentes aportaron, «NVMe IOCTL» si
/// solo el lector nativo, «Windows CIM» si solo CIM y None si ninguna.
/// `smart` puede ser None (lectura fallida): igualmente se fija la fuente.
///
/// Tras fusionar recalcula `vida_util_pct` a partir del desgaste vigente
/// (100.0 - desgaste, acotado a 0..100 con 1 decimal); si el desgaste es None,
/// `vida_util_pct` queda en None.
fn fusionar_smart_nvme(disco: &mut Value, smart: Option<&Value>) {
    let smart = smart.and_then(Value::as_object);
    let disco_obj = disco.as_object_mut().expect("disco siempre es objeto");
    let cim_trajo = trae_alguna(Some(disco_obj), &CIM_SMART_CLAVES);
    let nvme_trajo = trae_alguna(smart, &NVME_SMART_CLAVES);
    if let Some(smart) = smart {
        for clave in NVME_SMART_CLAVES {
            let Some(valor) = smart.get(clave) else { continue };
            if valor.is_null() {
                continue;
            }
            let entrada_vacia = disco_obj
                .get(clave)
                .map(|v| v.is_null())
                .unwrap_or(true);
            if entrada_vacia {
                disco_obj.insert(clave.to_string(), valor.clone());
            }
        }
    }
    // Vida útil derivada del desgaste vigente (0 % es dato válido: 100.0).
    let desgaste = disco_obj.get("desgaste_pct").and_then(Value::as_f64);
    if let Some(desgaste) = desgaste {
        disco_obj.insert(
            "vida_util_pct".to_string(),
            json!(((100.0f64 - desgaste).max(0.0) * 10.0).round() / 10.0),
        );
    }
    disco_obj.insert(
        "fuente_smart".to_string(),
        if cim_trajo && nvme_trajo {
            json!("Mixto")
        } else if nvme_trajo {
            json!("NVMe IOCTL")
        } else if cim_trajo {
            json!("Windows CIM")
        } else {
            Value::Null
        },
    );
}

/// Añade la lectura nativa SMART a los discos NVMe de la lista (nunca lanza;
/// equivalente a `_completar_smart_nvme`).
///
/// Solo con privilegios de administrador y un DeviceId numérico válido: para
/// cada disco NVMe consulta `leer_smart_nvme` (IOCTL_STORAGE_QUERY_PROPERTY) y
/// fusiona lo que CIM no trajo. Los discos SATA/USB y los controladores que no
/// respondan al IOCTL conservan íntegros los valores de CIM
/// (Get-StorageReliabilityCounter), que sigue siendo el respaldo.
///
/// Todos los discos pasan por la fusión (aunque su lectura NVMe falle o no
/// aplique) para que `fuente_smart` refleje el origen real de sus métricas.
fn completar_smart_nvme(discos: &mut [Value]) {
    let admin = crate::config::es_admin();
    for d in discos.iter_mut() {
        let mut smart = None;
        if admin && d.get("tipo").and_then(Value::as_str) == Some("NVMe") {
            if let Some(device_id) = device_id_o_none(d.get("device_id")) {
                smart = leer_smart_nvme(device_id);
            }
        }
        fusionar_smart_nvme(d, smart.as_ref());
    }
}

// ---------------------------------------------------------------------------
// Salud de discos (GET /api/sistema/discos)
// ---------------------------------------------------------------------------

/// Script PowerShell de Get-PhysicalDisk (equivalente a `_salud_discos`).
///
/// Itera SIEMPRE sobre @(Get-PhysicalDisk) y obtiene el contador de fiabilidad
/// por tubería desde el objeto físico REAL dentro del mismo bucle:
///
///     $c = $null; try { $c = $x | Get-StorageReliabilityCounter -ErrorAction Stop }
///     catch { $c = $null }
///
/// Motivo del patrón (bug histórico): el parámetro -PhysicalDisk del cmdlet
/// exige un CimInstance (MSFT_PhysicalDisk). Hacer antes
/// `Get-PhysicalDisk | Select-Object ...` produce PSCustomObject y la
/// transformación de argumento falla; con $ErrorActionPreference=SilentlyContinue
/// el error se silencía, $c quedaba null y Temperature/Wear nunca llegaban al
/// frontend. La tubería desde el objeto real evita además cruces frágiles por
/// DeviceId/UniqueId entre consultas separadas.
///
/// Sin administrador, Get-StorageReliabilityCounter lanza PermissionDenied: el
/// catch por disco lo convierte en campos null (el disco se lista igual).
fn script_salud_discos() -> String {
    [
        "$ErrorActionPreference='SilentlyContinue';",
        "$r=@();",
        "foreach($x in @(Get-PhysicalDisk)){",
        "$o=[ordered]@{};",
        "$o.NAME=[string]$x.FriendlyName;",
        "$o.TYPE=[string]$x.MediaType;",
        "$o.BUS=[string]$x.BusType;",
        "$o.SIZE=[long]$x.Size;",
        "$o.HEALTH=[string]$x.HealthStatus;",
        "$o.OPS=[string]$x.OperationalStatus;",
        "$o.DEVID=if($null -ne $x.DeviceId){[int]$x.DeviceId}else{$null};",
        "$o.LETTERS=@(); if($null -ne $x.DeviceId){ try{ $o.LETTERS=@(Get-Partition -DiskNumber ([int]$x.DeviceId) -ErrorAction Stop | Where-Object { $_.DriveLetter } | ForEach-Object { ([string]$_.DriveLetter).ToUpper() + ':' } | Sort-Object -Unique) }catch{ $o.LETTERS=@() } };",
        "$c=$null;",
        "try { $c = $x | Get-StorageReliabilityCounter -ErrorAction Stop }",
        " catch { $c=$null };",
        "if($c){",
        "$o.TEMP=$c.Temperature;",
        "$o.WEAR=$c.Wear;",
        "$o.HOURS=$c.PowerOnHours;",
        "$o.RE=$c.ReadErrorsTotal;",
        "$o.REC=$c.ReadErrorsCorrected;",
        "$o.WE=$c.WriteErrorsTotal;",
        "$o.WEC=$c.WriteErrorsCorrected;",
        "};",
        "$r+=$o};",
        "ConvertTo-Json -InputObject $r -Depth 4 -Compress",
    ]
    .join("")
}

/// Lee la salud de los discos físicos con PowerShell (nunca lanza;
/// equivalente a `_salud_discos`). Devuelve `{"ok": true, "discos": [...]}` o
/// `{"ok": false, "error": "..."}`. Sobre esos datos CIM se superpone la
/// lectura nativa del lector NVMe para los discos NVMe con DeviceId numérico.
pub fn salud_discos() -> Value {
    // Margen amplio: la consulta encadena WMI por disco (puede haber varios).
    match api_common::ps_ejecutar(&script_salud_discos(), Duration::from_secs(120)) {
        Ok(out) => {
            let datos = crate::diagnostico::extraer_json_lista(out.trim());
            let crudos = crate::diagnostico::a_lista(datos.as_ref());
            let mut discos = normalizar_discos(&crudos);
            completar_smart_nvme(&mut discos);
            json!({ "ok": true, "discos": discos })
        }
        Err(e) => json!({ "ok": false, "error": e }),
    }
}

/// `GET /api/sistema/discos`: salud de discos físicos (Get-PhysicalDisk +
/// SMART nativo si hay administrador). «admin» permite al frontend avisar de
/// que los sensores SMART requieren elevación cuando ninguno trajo métricas.
pub async fn api_discos() -> axum::response::Response {
    let resultado = api_common::bloqueante(salud_discos).await.unwrap_or_else(|e| {
        json!({ "ok": false, "error": format!("No se pudo consultar la salud de los discos: {e}") })
    });
    let mut resultado = resultado;
    if let Some(obj) = resultado.as_object_mut() {
        obj.insert("admin".to_string(), json!(crate::config::es_admin()));
    }
    api_common::json_resp(resultado)
}

// ---------------------------------------------------------------------------
// Pruebas
// ---------------------------------------------------------------------------

#[cfg(test)]
mod pruebas {
    use super::*;

    /// Construye una página SMART / Health de 512 bytes con los valores dados.
    fn pagina_de_prueba() -> Vec<u8> {
        let mut p = vec![0u8; 512];
        p[0] = 0x11; // critical_warning: bitmask de alerta
        // Temperatura 35 °C -> 308 K = 0x0134 LE.
        p[1] = 0x34;
        p[2] = 0x01;
        p[3] = 90; // available_spare
        p[4] = 10; // available_spare_threshold
        p[5] = 42; // percentage_used
        // Data Units Read = 1 000 000 (u128 LE en 32..48): 1e6 * 512000 / 1e12
        // = 0.512 TB -> 0.51.
        p[32..40].copy_from_slice(&1_000_000u64.to_le_bytes());
        // Data Units Written = 2 500 000 -> 1.28 TB.
        p[48..56].copy_from_slice(&2_500_000u64.to_le_bytes());
        // Power Cycles = 1234.
        p[112..120].copy_from_slice(&1234u64.to_le_bytes());
        // Power On Hours = 5678.
        p[128..136].copy_from_slice(&5678u64.to_le_bytes());
        // Unsafe Shutdowns = 7.
        p[144..152].copy_from_slice(&7u64.to_le_bytes());
        // Media Errors = 3.
        p[160..168].copy_from_slice(&3u64.to_le_bytes());
        // Tiempos de temperatura (minutos).
        p[192..196].copy_from_slice(&12u32.to_le_bytes());
        p[196..200].copy_from_slice(&3u32.to_le_bytes());
        p
    }

    #[test]
    fn pagina_normal_extrae_todas_las_metricas() {
        let pagina = pagina_de_prueba();
        let smart = parsear_pagina_smart(&pagina).expect("página de 512 B");
        assert_eq!(smart["critical_warning"], json!(0x11));
        assert_eq!(smart["temperatura_c"], json!(35.0));
        assert_eq!(smart["repuesto_disponible_pct"], json!(90.0));
        assert_eq!(smart["desgaste_pct"], json!(42.0));
        assert_eq!(smart["tbw_tb"], json!(1.28));
        assert_eq!(smart["tbr_tb"], json!(0.51));
        assert_eq!(smart["ciclos_encendido"], json!(1234));
        assert_eq!(smart["horas_encendido"], json!(5678));
        assert_eq!(smart["errores_medios"], json!(3));
        assert_eq!(smart["tiempo_temp_aviso_min"], json!(12));
        assert_eq!(smart["tiempo_temp_critica_min"], json!(3));
    }

    #[test]
    fn percentage_used_puede_superar_100() {
        let mut pagina = pagina_de_prueba();
        pagina[5] = 255; // u8: máximo del spec, no se recorta a 100.
        let smart = parsear_pagina_smart(&pagina).unwrap();
        assert_eq!(smart["desgaste_pct"], json!(255.0));
    }

    #[test]
    fn contadores_u128_grandes_se_emiten_como_float() {
        let mut pagina = pagina_de_prueba();
        // Power Cycles con el bit 64 encendido: no cabe en u64.
        pagina[112 + 8] = 1;
        let smart = parsear_pagina_smart(&pagina).unwrap();
        let esperado = (1u128 << 64) + 1234;
        assert_eq!(smart["ciclos_encendido"], json!(esperado as f64));
        // Contador normal sigue siendo entero JSON.
        assert!(smart["horas_encendido"].is_u64());
    }

    #[test]
    fn temperatura_fuera_de_rango_queda_en_none() {
        let mut pagina = pagina_de_prueba();
        // 0 K -> -273 °C: fuera de -20..120.
        pagina[1] = 0;
        pagina[2] = 0;
        let smart = parsear_pagina_smart(&pagina).unwrap();
        assert!(smart["temperatura_c"].is_null());
    }

    #[test]
    fn buffer_corto_se_rechaza() {
        assert!(parsear_pagina_smart(&[0u8; 511]).is_none());
        assert!(parsear_pagina_smart(&[]).is_none());
        // 512 bytes exactos sí se acepta.
        assert!(parsear_pagina_smart(&[0u8; 512]).is_some());
    }

    #[test]
    fn fusion_respeta_el_cero_y_asigna_fuente() {
        // CIM trajo desgaste 0 (dato válido: vida útil 100.0).
        let mut disco = json!({
            "tipo": "NVMe",
            "desgaste_pct": 0.0,
            "vida_util_pct": 100.0,
            "horas_encendido": 10.0,
            "temperatura_c": null,
            "tbw_tb": null,
        });
        let smart = json!({
            "temperatura_c": 35.0,
            "desgaste_pct": 42.0,
            "tbw_tb": 1.28,
            "ciclos_encendido": 0,
        });
        fusionar_smart_nvme(&mut disco, Some(&smart));
        // CIM manda sobre desgaste: 0 se conserva y la vida útil se recalcula.
        assert_eq!(disco["desgaste_pct"], json!(0.0));
        assert_eq!(disco["vida_util_pct"], json!(100.0));
        // El lector nativo cubre los huecos (temperatura, TBW) y las exclusivas.
        assert_eq!(disco["temperatura_c"], json!(35.0));
        assert_eq!(disco["tbw_tb"], json!(1.28));
        assert_eq!(disco["ciclos_encendido"], json!(0));
        assert_eq!(disco["fuente_smart"], json!("Mixto"));
    }

    #[test]
    fn fusion_sin_fuentes_deja_fuente_nula() {
        let mut disco = json!({ "tipo": "SATA", "desgaste_pct": null });
        fusionar_smart_nvme(&mut disco, None);
        assert!(disco["fuente_smart"].is_null());
        assert!(disco["vida_util_pct"].is_null());
    }

    #[test]
    fn normalizar_discos_mapea_el_contrato() {
        let crudo = json!({
            "NAME": "Samsung SSD 970 EVO Plus 1TB",
            "TYPE": "Unsealed",
            "BUS": "NVMe",
            "SIZE": 1000204886016i64,
            "HEALTH": "Healthy",
            "OPS": "OK",
            "DEVID": 0,
            "LETTERS": ["C:"],
            "TEMP": 35.0,
            "WEAR": 2.0,
            "HOURS": 1234.0,
        });
        let discos = normalizar_discos(&[crudo]);
        assert_eq!(discos.len(), 1);
        let d = &discos[0];
        assert_eq!(d["tipo"], json!("NVMe"));
        assert_eq!(d["bus"], json!("NVMe"));
        assert_eq!(d["gb"], json!(931.5));
        assert_eq!(d["vida_util_pct"], json!(98.0));
        assert_eq!(d["device_id"], json!(0));
        assert_eq!(d["letras"], json!(["C:"]));
        assert!(d["repuesto_disponible_pct"].is_null());
        assert!(d["fuente_smart"].is_null());
    }

    #[test]
    fn letras_normalizadas_acepta_cadena_o_lista() {
        assert_eq!(letras_normalizadas(Some(&json!("c:"))), vec!["C:".to_string()]);
        // «basura» empieza por letra: como en AAL se toma la primera letra
        // («B:»); los números y nulos se descartan (primera letra no
        // alfabética).
        assert_eq!(
            letras_normalizadas(Some(&json!(["d:", "C:", "basura", null, 3]))),
            vec!["B:".to_string(), "C:".to_string(), "D:".to_string()]
        );
        assert!(letras_normalizadas(None).is_empty());
        assert!(letras_normalizadas(Some(&json!(""))).is_empty());
    }

    #[test]
    fn tamaño_del_buffer_es_la_formula_obligada() {
        // La fórmula obligada: offset de AdditionalParameters + datos específicos
        // + página. size_of::<ConsultaPropiedad>() valdría 12 (3 de relleno) y
        // corromería ProtocolDataOffset.
        assert_eq!(TAM_CONSULTA, 560);
        assert_eq!(
            std::mem::offset_of!(ConsultaPropiedad, parametros_adicionales)
                + std::mem::size_of::<DatosEspecificos>()
                + TAM_LOG_PAGINA,
            TAM_CONSULTA
        );
    }
}