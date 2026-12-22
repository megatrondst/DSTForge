"use strict";
const TOKEN=(document.querySelector('meta[name="session-token"]')||{content:""}).content;
const COLORES={"Juegos":"#22c55e","Otros":"#38bdf8","Modelos IA":"#a855f7","Sistema":"#f97316","Instaladores":"#a3e635","C\u00f3digo":"#3b82f6","V\u00eddeos":"#ef4444","Temp":"#eab308","Comprimidos":"#b45309","Im\u00e1genes":"#ec4899","Documentos":"#e2e8f0","M\u00fasica":"#14b8a6"};
const STOR_CAT_KEYS={"Juegos":"juegos","Otros":"otros","Modelos IA":"modelos_ia","Sistema":"sistema","Instaladores":"instaladores","Código":"codigo","Vídeos":"videos","Temp":"temp","Comprimidos":"comprimidos","Imágenes":"imagenes","Documentos":"documentos","Música":"musica"};
function STOR_CAT_TXT(nom){const k=STOR_CAT_KEYS[nom];return k?TR(k):nom;}
// v2.1 (I4): el backend envía la etiqueta ES «Todos los discos» como sentinel
// de escaneo completo; se traduce en el frontend sin tocar la lógica del backend.
function RAIZ_TXT(r){const x=String(r==null?"":r);return x==="Todos los discos"?TR("todos_los_discos"):x;}
const $=(id)=>document.getElementById(id);
let RES=null,TAB="resumen",AVISO=null,AVISO_RESULTADO=null,RES_CACHE=false;
const VISTO={apps:15,carpetas:15,grandes:15};
const FILTRO={apps:"",carpetas:"",grandes:""};
const SEL=new Set();
const LIMPIADO=new Set();
// ---- Modo de interfaz: Normal | Avanzado ------------------------------------
// v2.1 (I6): fuente única del modo UI = PREFS.modo_ui del servidor
// (ui_prefs.json vía GET /api/ui/preferencias). Ya NO se lee ni se escribe
// localStorage: así la instancia normal y la elevada (webview_admin con
// data_directory propio) comparten exactamente el mismo modo. El cambio es
// instantáneo: solo se conmutan clases de <body> y los elementos .solo-avanzado
// se ocultan por CSS (el DOM permanece intacto).
let MODO_UI="normal";
function aplicarModoUi(modo){
  const m=(modo==="normal")?"normal":"avanzado";
  MODO_UI=m;
  try{
    if(document&&document.body&&document.body.classList){
      document.body.classList.toggle("modo-normal",m==="normal");
      document.body.classList.toggle("modo-avanzado",m!=="normal");
    }
  }catch(e){ /* cosmético */ }
  try{
    document.querySelectorAll(".modo-ui-op").forEach(b=>{
      const activo=(b.dataset&&b.dataset.modo===m)||(b.getAttribute&&b.getAttribute("data-modo")===m);
      if(activo)b.classList.add("activo"); else b.classList.remove("activo");
    });
  }catch(e){ /* cosmético */ }
  // Si el modo Normal oculta la pestaña activa (Carpetas/Red), se vuelve a
  // Resumen para no dejar al usuario en una pestaña invisible.
  if(m==="normal"&&(TAB==="carpetas"||TAB==="red")){
    TAB="resumen";
    try{ renderTabs(); }catch(e){ /* tolerante a stubs */ }
  }
}
// ---- v2.0.x: preferencias de interfaz (persistidas en el servidor) + i18n --
// Las 5 preferencias viven SOLO en el backend (`%LOCALAPPDATA%\DSTForge\
// ui_prefs.json`, GET/POST /api/ui/preferencias): la instancia normal y la
// instancia elevada (webview_admin con data_directory separado) no comparten
// localStorage, así que el servidor es la única fuente de verdad. `auto_escanear`
// se lee EXCLUSIVAMENTE de GET /api/ui/preferencias (nunca de localStorage).
const PREFS={idioma:"es",posicion_pestanas:"arriba",transparencia:true,modo_ui:"normal",auto_escanear:true,bienvenida_vista:false,minimizar_a_bandeja:false};
// Flag en memoria (único por instancia): el auto-escaneo se lanza como máximo
// una vez por arranque, aunque exista caché reciente (dstforge_last_scan.json).
let autoScanLanzado=false;
let IDIOMA="es";
const I18N={
  es:{
    // Topbar / escaneo
    modo_aria:"Modo de interfaz",
    modo_normal:"Normal",
    modo_avanzado:"Avanzado",
    modo_normal_tip:"Interfaz simplificada",
    modo_avanzado_tip:"Todas las herramientas",
    escanear_discos:"Escanear todos los discos",
    escanear_carpeta:"Escanear carpeta",
    escaneando:"Escaneando\u2026",
    escaneo_iniciando:"Iniciando escaneo...",
    escaneo_en_curso:"Escaneo en curso\u2026 el resumen aparecer\u00e1 al terminar.",
    escaneo_progreso:"Escaneando\u2026 {archivos} archivos \u00b7 {bytes}{actual}",
    ruta_carpeta_placeholder:"Ruta de carpeta, p. ej. C:\\Users\\Usuario\\Downloads",
    admin_badge:"Administrador",
    admin_badge_tip:"DSTForge se está ejecutando con privilegios de administrador (token elevado).",
    modo_administrador:"Modo administrador",
    modo_administrador_tip:"DSTForge se ejecuta sin elevación: pulsa para reiniciar como administrador (UAC).",
    // Popover de opciones
    opciones:"Opciones",
    opt_idioma:"Idioma",
    opt_posicion:"Posición de las pestañas",
    opt_arriba:"Arriba",
    opt_izquierda:"Izquierda",
    opt_transparencia:"Transparencia (Acrylic)",
    opt_transparencia_nota:"Efecto Acrylic nativo de Windows. Desactívalo para usar el tema sólido.",
    opt_auto_escanear:"Escanear al iniciar",
    opt_auto_escanear_rec:"(Recomendado)",
    opt_auto_escanear_nota:"Lanza «Escanear todos los discos» automáticamente al abrir la app.",
    // v2.5: bandeja del sistema opcional
    opt_bandeja:"Minimizar a la bandeja",
    opt_bandeja_nota:"Al cerrar la ventana, DSTForge sigue abierto en la bandeja. Clic izquierdo para abrirlo; «Salir» del menú para cerrar de verdad.",
    // Pestañas
    tab_resumen:"Resumen",
    tab_limpieza:"Limpieza",
    tab_sistema:"Sistema",
    tab_actualizaciones:"Actualizaciones",
    tab_apps:"Apps",
    tab_carpetas:"Carpetas",
    tab_apps_full:"Aplicaciones y juegos",
    tab_carpetas_full:"Carpetas y archivos",
    tab_red:"Red",
    tab_ajustes:"Ajustes",
    // Banner de bienvenida
    banner_vacio:"Pulsa «Escanear todos los discos» o escanea una carpeta para empezar.",
    banner_titulo:"Bienvenido a DSTForge.",
    banner_texto:"Todo ocurre en tu equipo: no hay servidores ni envío de datos a Internet. El escaneo es de solo lectura y DSTForge siempre te pide confirmación antes de limpiar o modificar nada.",
    banner_entendido:"Entendido",
    // Tarjetas métricas del Resumen
    metric_total:"Total escaneado",
    metric_archivos:"Archivos analizados",
    metric_tiempo:"Tiempo de escaneo",
    metric_recuperable:"Espacio recuperable (SEGURO)",
    mas:"más",
    menos:"menos",
    que_escaneo_anterior:"que en el escaneo anterior.",
    // Secciones del escaneo
    espacio_disponible:"Espacio disponible",
    // Estado gaming
    gaming_estado:"Estado gaming",
    gaming_actualizar:"Actualizar",
    gaming_consultando:"Consultando el estado gaming…",
    estado_activado:"Activado",
    estado_desactivado:"Desactivado",
    estado_desconocido:"Desconocido",
    estado_habilitado_sin_ejecutar:"Habilitado (sin ejecutar)",
    // Botones
    soporte_oficial:"Soporte oficial",
    utilidad_oficial:"Utilidad oficial",
    copiar_modelo:"Copiar modelo",
    reinstalar:"Reinstalar",
    reinstalando:"Reinstalando…",
    respaldo_rapido:"Respaldo rápido «DSTForge»",
    abrir_carpeta:"Abrir carpeta",
    // Badges
    instalada:"Instalada",
    no_instalada:"No instalada",
    ya_instalada:"Ya instalada",
    aplicado:"Aplicado",
    por_defecto:"Por defecto",
    rec_ya_instalada_titulo:"Ya está instalada (detectada en el equipo). No es necesario instalarla.",
    // Modal de limpieza
    modal_titulo:"Vaciar seleccionados",
    modal_aviso_papelera:"⚠ Vaciar la Papelera de reciclaje afecta a todos los discos conectados.",
    modal_cancelar:"Cancelar",
    modal_confirmar:"Vaciar seleccionados",
    vaciando:"Vaciando…",
    // Aviso de caché
    aviso_cache:"Último escaneo{extra} — datos en caché; escanea de nuevo cuando quieras para actualizarlos.",
    cache_hace_menos_1min:"hace menos de 1 min",
    cache_hace:"hace {n} {u}",
    cache_el:"el {fecha}",
    error_desconocido:"error desconocido",
    error:"Error: ",
    copiar_salida:"Copiar salida",
    copiar_ruta:"Copiar ruta",
    mostrar_ruta_completa:"Mostrar ruta completa",
    abrir_ubicacion:"Abrir ubicaci\u00f3n",
    buscar:"Buscar",
    actualizar:"Actualizar",
    act_update_btn:"Actualizar",
    sistema:"Sistema",
    disco:"Disco",
    disco_principal:"Disco principal",
    completado:"Completado",
    error_2:"Error",
    sin_fecha:"Sin fecha",
    ejecutar:"Ejecutar",
    cerrar:"Cerrar",
    cargando:"Cargando",
    estado:"Estado",
    accion:"Acci\u00f3n",
    proceso:"Proceso",
    puerto:"Puerto",
    servidor:"Servidor",
    host:"Host",
    host_2:"Host:",
    media:"Media",
    min:"M\u00edn",
    max:"M\u00e1x",
    min_max:"M\u00edn / M\u00e1x",
    fecha:"Fecha",
    descripcion:"Descripci\u00f3n",
    tamano:"Tama\u00f1o",
    archivos:"Archivos",
    seccion:"Secci\u00f3n",
    carpeta:"Carpeta:",
    carpeta_2:"Carpeta",
    carpetas:"Carpetas",
    registro:"Registro",
    tarea:"Tarea",
    todas:"Todas",
    todos:"Todos",
    reiniciar:"Reiniciar",
    aplicar:"Aplicar",
    actual:"Actual",
    continuar:"\u00bfContinuar?",
    continuar_2:"\n\n\u00bfContinuar?",
    resultado_s:" resultado(s)",
    mostrar_mas:"Mostrar m\u00e1s (",
    buscar_duplicados:"Buscar duplicados",
    seguro:"SEGURO",
    cuidado:"CUIDADO",
    simulacion:"Simulaci\u00f3n",
    limpieza:"Limpieza",
    equipo:"Equipo",
    adaptador:"Adaptador",
    senal:"Se\u00f1al",
    recepcion:"Recepci\u00f3n",
    transmision:"Transmisi\u00f3n",
    conexion_actual:"Conexi\u00f3n actual",
    direccion_ip:"Direcci\u00f3n IP",
    mascara_de_subred:"M\u00e1scara de subred",
    velocidad_del_enlace:"Velocidad del enlace",
    interfaz:"Interfaz",
    direccion_local:"Direcci\u00f3n local",
    remoto:"Remoto",
    pid:"PID",
    establecidas:"Establecidas",
    escuchando:"Escuchando",
    trazando:"Trazando\u2026",
    trazar_ruta:"Trazar ruta",
    latencia_media:"Latencia media",
    jitter:"Jitter",
    perdida_de_paquetes:"P\u00e9rdida de paquetes",
    numero_de_pings:"N\u00famero de pings",
    mas_rapido:"M\u00e1s r\u00e1pido",
    vida_util:"Vida \u00fatil",
    vida_util_2:"Vida \u00fatil ",
    datos_escritos:"Datos escritos",
    tiempo_temp_critica:"Tiempo temp. cr\u00edtica",
    usado:"% usado",
    usado_2:"usado ",
    asignado_2:"asignado ",
    puntos_disponibles_2:" \u00b7 {n} punto(s) disponible(s)",
    en_ruta:" en ",
    lim_papelera_todos:"Papelera de reciclaje (todos los vol\u00famenes)",
    lim_temp_usuario:"Archivos temporales del usuario",
    lim_temp_sistema:"Archivos temporales del sistema",
    lim_cache_wu:"Cach\u00e9 de Windows Update",
    lim_crashdumps:"Volcados de fallos (CrashDumps)",
    lim_minidumps:"Volcados de memoria (Minidump)",
    lim_cache_pip:"Cach\u00e9 de pip",
    lim_cache_npm_local:"Cach\u00e9 de npm (Local)",
    lim_cache_npm_roaming:"Cach\u00e9 de npm (Roaming)",
    lim_cache_pnpm:"Cach\u00e9 de pnpm",
    lim_cache_uv:"Cach\u00e9 de uv",
    lim_cache_nuget_v3:"Cach\u00e9 de NuGet (v3)",
    lim_cache_nuget_clasica:"Cach\u00e9 de NuGet (cl\u00e1sica)",
    lim_cache_yarn:"Cach\u00e9 de Yarn",
    lim_cache_pyinstaller:"Cach\u00e9 de PyInstaller",
    lim_cache_gradle:"Cach\u00e9 de Gradle",
    lim_cache_pat:"Cach\u00e9 {app} ({det})",
    app_tipo_juego_steam:"Juego de Steam",
    app_tipo_instalacion:"Instalaci\u00f3n",
    recapp_python_ultima:"Python (\u00faltima versi\u00f3n)",
    n:"N\u00ba",
    vbs_aislamiento_de_nucleo:"VBS / Aislamiento de n\u00facleo",
    ahorro_de_energia:"Ahorro de energ\u00eda",
    memoria_ram:"Memoria (RAM)",
    graficos_escritorio:"Gr\u00e1ficos (Escritorio)",
    graficos_3d_juegos:"Gr\u00e1ficos 3D (Juegos)",
    tarjeta_grafica:"Tarjeta gr\u00e1fica",
    dispositivo:"Dispositivo",
    plan_de_energia:"Plan de energ\u00eda:",
    hibernacion:"Hibernaci\u00f3n: ",
    inicio_rapido:"Inicio r\u00e1pido: ",
    proteccion_del_sistema:"Protecci\u00f3n del sistema: ",
    archivos_detectados:"Archivos detectados: ",
    log_historial_y_respaldos_de_dstforge_se_guardan_e:"Log, historial y respaldos de DSTForge se guardan en:",
    descripcion_opcional:"Descripci\u00f3n (opcional):",
    sin_descripcion:"(sin descripci\u00f3n)",
    juegos:"Juegos",
    otros:"Otros",
    codigo:"C\u00f3digo",
    imagenes:"Im\u00e1genes",
    musica:"M\u00fasica",
    videos:"V\u00eddeos",
    instaladores:"Instaladores",
    documentos:"Documentos",
    comprimidos:"Comprimidos",
    temp:"Temp",
    modelos_ia:"Modelos IA",
    bing_weather_clima:"Bing Weather (Clima)",
    get_started_consejos:"Get Started (consejos)",
    people_contactos:"People (Contactos)",
    comparativa_con_el_escaneo_anterior:"Comparativa con el escaneo anterior",
    escaneo_completo_del:"Escaneo completo del ",
    la_categoria_que_mas_subio_fue:"La categor\u00eda que m\u00e1s subi\u00f3 fue ",
    la_categoria_que_mas_bajo_fue:"La categor\u00eda que m\u00e1s baj\u00f3 fue ",
    critico:"Cr\u00edtico",
    discos:"Discos",
    uso_actual_de_cada_unidad_fija_escaneo:"Uso actual de cada unidad fija \u2014 escaneo: ",
    distribucion_del_almacenamiento_por_tipo_de_cont:"Distribuci\u00f3n del almacenamiento por tipo de contenido",
    el_historial_aparecera_aqui_tras_el_primer_escan:"El historial aparecer\u00e1 aqu\u00ed tras el primer escaneo completo de discos.",
    evolucion_del_espacio_usado_por_unidad_a_lo_larg:"Evoluci\u00f3n del espacio usado por unidad a lo largo del tiempo",
    ejecuta_un_segundo_escaneo_para_ver_la_tendencia:"Ejecuta un segundo escaneo para ver la tendencia.",
    evolucion_del_almacenamiento:"Evoluci\u00f3n del almacenamiento",
    espacio_usado_gb_por_unidad_a_lo_largo_de_los_es:"Espacio usado (GB) por unidad a lo largo de los escaneos completos",
    cargando_historial:"Cargando historial\u2026",
    secciones:"Secciones",
    aplicaciones_y_juegos:"Aplicaciones y juegos",
    instalacion_datos_de_usuario_appdata_programdata:"Instalaci\u00f3n + datos de usuario (AppData/ProgramData) agrupados por app \u2014 los juegos de steamapps\\common se listan por separado y no se cuentan dentro de \u00abSteam\u00bb \u2014 ",
    buscar_aplicacion_o_juego:"Buscar aplicaci\u00f3n o juego...",
    buscar_restos:"Buscar restos",
    busca_las_carpetas_que_esta_app_deja_atras_en_ap:"Busca las carpetas que esta app deja atr\u00e1s en AppData/ProgramData (umbral estricto de coincidencia).",
    restos_carpetas_residuales_en_appdata_programdat:"Restos: carpetas residuales en AppData/ProgramData tras desinstalar.",
    carpetas_mas_pesadas:"Carpetas m\u00e1s pesadas",
    tamano_recursivo_real_incluye_subcarpetas:"Tama\u00f1o recursivo real (incluye subcarpetas) \u2014 ",
    buscar_carpeta:"Buscar carpeta...",
    carpeta_recursiva:"Carpeta (recursiva)",
    archivos_grandes:"Archivos grandes",
    mas_de_200_mb_cada_uno:"M\u00e1s de 200 MB cada uno \u2014 ",
    buscar_archivo:"Buscar archivo...",
    archivos_pesados:"Archivos pesados",
    localiza_archivos_grandes_olvidados_por_tamano_m:"Localiza archivos grandes olvidados por tama\u00f1o m\u00ednimo y categor\u00eda \u2014 b\u00fasqueda de solo lectura (no borra nada)",
    ruta_de_la_carpeta_a_buscar:"Ruta de la carpeta a buscar\u2026",
    minimo:"M\u00ednimo:",
    tamano_minimo_en_mb:"Tama\u00f1o m\u00ednimo en MB",
    categoria:"Categor\u00eda:",
    indica_un_tamano_minimo_personalizado_valido_mb:"Indica un tama\u00f1o m\u00ednimo personalizado v\u00e1lido (MB).",
    falta_la_carpeta_a_buscar:"Falta la carpeta a buscar.",
    elige_una_carpeta_un_tamano_minimo_y_una_categor:"Elige una carpeta, un tama\u00f1o m\u00ednimo y una categor\u00eda, y pulsa \u00abBuscar\u00bb.",
    archivos_analizados:" archivos analizados \u00b7 ",
    archivo_s:" archivo(s) \u2265 ",
    no_se_encontraron_archivos_con_esos_filtros_en:"No se encontraron archivos con esos filtros en ",
    analisis_en:" \u00b7 an\u00e1lisis en ",
    mas_pesados_de:" m\u00e1s pesados de ",
    se_muestran_los:"Se muestran los ",
    buscar_duplicados_en_carpeta:"Buscar duplicados en carpeta",
    deteccion_en_3_fases_tamano_exacto_hash_parcial:"Detecci\u00f3n en 3 fases (tama\u00f1o exacto \u2192 hash parcial de 64 KB \u2192 SHA-256 completo) \u2014 selecci\u00f3n segura por grupo: siempre se conserva al menos una copia",
    se_bloquean_las_rutas_criticas_del_sistema_windo:"Se bloquean las rutas cr\u00edticas del sistema (Windows, Program Files, ProgramData). Los archivos se env\u00edan a la Papelera de reciclaje: nunca se borran de forma permanente y todo queda recuperable.",
    falta_la_carpeta_a_analizar:"\u26a0 Falta la carpeta a analizar.",
    elige_una_carpeta_por_defecto_descargas_y_pulsa:"Elige una carpeta (por defecto Descargas) y pulsa \u00abBuscar duplicados\u00bb.",
    archivos_2:" archivos \u00b7 ",
    no_se_encontraron_duplicados_en:"No se encontraron duplicados en ",
    archivos_analizados_2:" archivos analizados",
    carpeta_3:" \u00b7 carpeta ",
    archivos_identicos:" archivos id\u00e9nticos \u00b7 ",
    cada_uno:" cada uno",
    conserva_al_menos_una_copia:"Conserva al menos una copia",
    para_enviar_copias_debes_dejar_siempre_al_menos:"Para enviar copias debes dejar siempre al menos una en su carpeta original.",
    grupos_con_mayor_espacio_recuperable:" grupos con mayor espacio recuperable.",
    archivo_s_a_la_papelera_de_reciclaje_quedan_recu:" archivo a la Papelera de reciclaje (queda recuperable; no se borra de forma permanente).\n\nSe conservar\u00e1 \u00a71\u00a7 archivos a la Papelera de reciclaje (quedan recuperables; no se borran de forma permanente).\n\nSe conservar\u00e1n ",
    copia_s_en_su_carpeta_original_continuar:" copia(s) en su carpeta original.\n\n\u00bfContinuar?",
    archivo_s_enviados_a_la_papelera:" archivo enviado a la Papelera (\u00a71\u00a7 archivos enviados a la Papelera (",
    recuperables_vuelve_a_buscar_para_actualizar_los:") \u2014 recuperables. Vuelve a buscar para actualizar los grupos.",
    restos_de:"Restos de \u00ab",
    carpetas_que_coinciden_con_esta_aplicacion_en_ap:"Carpetas que coinciden con esta aplicaci\u00f3n en %APPDATA%, %LOCALAPPDATA% y %PROGRAMDATA% (umbral estricto) \u2014 marca las que quieras enviar a la Papelera",
    buscando_restos:"Buscando restos\u2026",
    no_se_encontraron_carpetas_de_restos_para_esta_a:"No se encontraron carpetas de restos para esta aplicaci\u00f3n.",
    carpeta_s:" carpeta(s) \u00b7 ",
    archivo_s_2:" archivo(s)",
    enviar_a_la_papelera:"Enviar a la papelera",
    carpeta_s_de_restos_a_la_papelera_de_reciclaje_q:" carpeta de restos a la Papelera de reciclaje (queda recuperable).\n\n\u00bfContinuar?\u00a71\u00a7 carpetas de restos a la Papelera de reciclaje (quedan recuperables).\n\n\u00bfContinuar?",
    se_enviaran:"Se enviar\u00e1n ",
    elemento_s_enviados_a_la_papelera:" elemento enviado a la Papelera (\u00a71\u00a7 elementos enviados a la Papelera (",
    no_hay_elementos_seleccionables_para_limpiar:"No hay elementos seleccionables para limpiar.",
    a_la_papelera:" a la papelera",
    enviar_a_papelera:"Enviar a Papelera",
    enviar:"Enviar ",
    enviado_a_la_papelera:"Enviado a la Papelera: ",
    archivo_s_recuperables:" archivo (recuperable).\u00a71\u00a7 archivos (recuperables).",
    error_al_enviar_a_la_papelera:"Error al enviar a la Papelera: ",
    volver_a_buscar:"Volver a buscar",
    archivos_borrados:" archivos borrados",
    omitidos_por_permisos:" omitidos por permisos",
    omitidos_por_estar_en_uso:" omitidos por estar en uso",
    nada_que_limpiar_de_momento_o_todo_ya_ha_sido_li:"Nada que limpiar de momento \u2014 o todo ya ha sido limpiado en esta sesi\u00f3n.",
    recomendaciones:"Recomendaciones",
    vaciar_seleccionados:"Vaciar seleccionados (",
    vaciar_seleccionados_2:"Vaciar seleccionados",
    se_vaciaran:"Se vaciar\u00e1n ",
    elemento_s_por_un_total_estimado_de:" elemento(s) por un total estimado de ",
    que_puedes_vaciar_con_seguridad_y_que_conviene_r:"Qu\u00e9 puedes vaciar con seguridad y qu\u00e9 conviene revisar \u2014 cach\u00e9s del sistema y del usuario actual (independientes de la carpeta escaneada)",
    vaciar_con_casillas_de_verificacion:"Vaciar con casillas de verificaci\u00f3n",
    seleccionar_todo:" Seleccionar todo",
    papelera_del_sistema:"Papelera del sistema",
    se_necesita_ejecutar_la_app_como_administrador_p:"Se necesita ejecutar la app como Administrador para vaciar esta carpeta.",
    requiere_administrador:"Requiere administrador",
    requiere_administrador_para_vaciarse:"Requiere Administrador para vaciarse.",
    limpiar_este:"Limpiar este",
    limpiando:"Limpiando\u2026",
    solo_informativa_no_se_borra_directamente_con_se:"Solo informativa \u2014 no se borra directamente con \u201cSeleccionar todo\u201d: revisa cada elemento y decide manualmente",
    sistema_no_borrar:"Sistema / No borrar",
    archivo_critico_de_windows_pagefile_hiberfil_swa:"Archivo cr\u00edtico de Windows (pagefile/hiberfil/swapfile): no debe borrarse.",
    archivo_critico_de_windows_solo_informativo_no_s:"Archivo cr\u00edtico de Windows: solo informativo, no se borra.",
    se_borra_el_archivo_suelto:"Se borra el archivo suelto.",
    se_vacia_el_contenido_de_la_carpeta:"Se vac\u00eda el contenido de la carpeta.",
    k:"\u26a0 ",
    en_ejecucion_cierralo_antes_de_limpiar:" en ejecuci\u00f3n \u2014 ci\u00e9rralo antes de limpiar",
    la_app_debe_cerrarse_antes_de_limpiar_su_cache_s:"La app debe cerrarse antes de limpiar su cach\u00e9 (sus archivos est\u00e1n en uso).",
    error_al_limpiar:"Error al limpiar: ",
    auditor_de_modelos_ia_gguf_safetensors:"Auditor de modelos IA (.gguf / .safetensors)",
    analizar_modelos:"Analizar modelos",
    volver_a_analizar:"Volver a analizar",
    error_al_analizar_los_modelos:"Error al analizar los modelos: ",
    aun_no_hay_analisis_pulsa_analizar_modelos_para:"A\u00fan no hay an\u00e1lisis. Pulsa \u00abAnalizar modelos\u00bb para buscar descargas incompletas, shards hu\u00e9rfanos y cuantizaciones m\u00faltiples en tus rutas de modelos IA.",
    shard_s_huerfano_s:" shard(s) hu\u00e9rfano(s) \u00b7 ",
    grupo_s_con_cuantizaciones_multiples:" grupo(s) con cuantizaciones m\u00faltiples",
    sin_hallazgos_no_se_detectaron_descargas_incompl:"Sin hallazgos: no se detectaron descargas incompletas, shards hu\u00e9rfanos ni cuantizaciones m\u00faltiples.",
    shards_huerfanos:"Shards hu\u00e9rfanos",
    faltan_las_partes:" \u2014 faltan las partes ",
    cuantizaciones_multiples_del_mismo_modelo:"Cuantizaciones m\u00faltiples del mismo modelo",
    archivo_s_a_la_papelera_de_reciclaje_quedaran_re:" archivo a la Papelera de reciclaje?\nQuedar\u00e1 recuperable (no se borra de forma permanente).\u00a71\u00a7 archivos a la Papelera de reciclaje?\nQuedar\u00e1n recuperables (no se borran de forma permanente).",
    exe_msi_con_mas_de_30_dias_solo_informativo_envi:".exe / .msi con m\u00e1s de 30 d\u00edas \u2014 solo informativo; enviar a la Papelera es recuperable",
    instaladores_olvidados_en_descargas:"Instaladores olvidados en Descargas",
    buscar_instaladores_antiguos:"Buscar instaladores antiguos",
    archivos_punto:" archivo(s) \u00b7 ",
    error_al_buscar_instaladores:"Error al buscar instaladores: ",
    aun_no_hay_busqueda_pulsa_buscar_instaladores_an:"A\u00fan no hay b\u00fasqueda. Pulsa \u00abBuscar instaladores antiguos\u00bb para localizar .exe/.msi con m\u00e1s de 30 d\u00edas en Descargas.",
    sin_hallazgos_no_hay_instaladores_antiguos_en_de:"Sin hallazgos: no hay instaladores antiguos en Descargas.",
    dias:" d\u00edas",
    instalador_es_antiguo_s_a_la_papelera_de_recicla:" instalador antiguo a la Papelera de reciclaje?\nQuedar\u00e1 recuperable (no se borra de forma permanente).\u00a71\u00a7 instaladores antiguos a la Papelera de reciclaje?\nQuedar\u00e1n recuperables (no se borran de forma permanente).",
    senal_wi_fi:"Se\u00f1al Wi\u2011Fi",
    adaptador_inalambrico_activo_netsh_wlan_show_int:"Adaptador inal\u00e1mbrico activo (netsh wlan show interfaces)",
    consultando_el_adaptador_activo:"Consultando el adaptador activo\u2026",
    sin_datos_del_adaptador:"Sin datos del adaptador.",
    no_se_pudo_leer_la_configuracion:"No se pudo leer la configuraci\u00f3n: ",
    origen_dns:"Origen DNS",
    servidores_dns:"Servidores DNS",
    sin_privilegios_de_administrador_las_acciones_qu:"Sin privilegios de administrador: las acciones que cambian la configuraci\u00f3n pueden fallar.",
    error_en_el_benchmark:"Error en el benchmark: ",
    benchmark_de_dns:"Benchmark de DNS",
    consulta_dns_real_udp_al_puerto_53_de_www_google:"Consulta DNS real (UDP al puerto 53) de www.google.com contra varios servidores \u2014 sin cach\u00e9 local del sistema",
    servidor_con_menor_latencia_media_en_este_benchm:"Servidor con menor latencia media en este benchmark.",
    coincide_con_el_servidor_dns_configurado_ahora_e:"Coincide con el servidor DNS configurado ahora en el adaptador.",
    dns_secundario_que_se_aplicara_con_aplicar:"DNS secundario que se aplicar\u00e1 con \u00abAplicar\u00bb.",
    alternativo_al_adaptador_activo:" (alternativo) al adaptador activo.",
    se_aplicara_el_dns:"Se aplicar\u00e1 el DNS ",
    al_adaptador_activo_la_configuracion_de_red_camb:") al adaptador activo. La configuraci\u00f3n de red cambiar\u00e1 al instante.\n\n\u00bfContinuar?",
    dns_mas_rapido:"DNS m\u00e1s r\u00e1pido: ",
    con:") con ",
    ms_de_media_en:" ms de media en ",
    restaurar_dns_automatico_dhcp:"Restaurar DNS autom\u00e1tico (DHCP)",
    no_se_pudieron_leer_las_conexiones:"No se pudieron leer las conexiones.",
    error_al_consultar_los_puertos:"Error al consultar los puertos: ",
    puertos_tcp_y_conexiones_por_proceso:"Puertos TCP y conexiones por proceso",
    puertos_en_escucha_y_conexiones_activas_con_el_p:"Puertos en escucha y conexiones activas con el proceso due\u00f1o (Get-NetTCPConnection)",
    buscar_puerto_proceso_o_pid:"Buscar puerto, proceso o PID\u2026",
    no_se_pudo_obtener_la_ip_publica:"No se pudo obtener la IP p\u00fablica.",
    sin_conexion_o_el_servicio_no_respondio:"Sin conexi\u00f3n o el servicio no respondi\u00f3: ",
    escribe_un_host_o_una_ip_para_trazar_la_ruta:"Escribe un host o una IP para trazar la ruta.",
    la_traza_no_pudo_completarse:"La traza no pudo completarse.",
    ip_publica_y_traza_rapida_tracert:"IP p\u00fablica y traza r\u00e1pida (tracert)",
    comprueba_tu_conexion_a_internet_y_la_ruta_hasta:"Comprueba tu conexi\u00f3n a internet y la ruta hasta un host (tracert corto de 12 saltos)",
    consultar_ip_publica:"Consultar IP p\u00fablica",
    consultando:"Consultando\u2026",
    ip_publica_detectada:"IP p\u00fablica detectada:",
    k_1_1_1_1_o_cloudflare_com:"1.1.1.1 o cloudflare.com",
    trazando_la_ruta_hasta_12_saltos_puede_tardar_un:"Trazando la ruta (hasta 12 saltos, puede tardar unos segundos)\u2026",
    limpieza_rapida_de_red:"Limpieza r\u00e1pida de red",
    acciones_de_diagnostico_y_restablecimiento_requi:"Acciones de diagn\u00f3stico y restablecimiento (requieren administrador)",
    limpiar_cache_dns:"Limpiar cach\u00e9 DNS",
    renovar_ip:"Renovar IP",
    ipconfig_release_y_renew:"ipconfig /release y /renew",
    la_conexion_se_cortara_temporalmente_durante_uno:"\u26a0 La conexi\u00f3n se cortar\u00e1 temporalmente durante unos segundos mientras se libera y renueva la IP. Los programas con conexi\u00f3n activa podr\u00edan perderla moment\u00e1neamente.",
    restablecer_winsock:"Restablecer Winsock",
    netsh_winsock_reset_pide_reiniciar:"netsh winsock reset (pide reiniciar)",
    se_restablece_el_catalogo_winsock_completo_requi:"\u26a0 Se restablece el cat\u00e1logo Winsock completo: requiere REINICIAR WINDOWS para aplicar los cambios. Cierra antes los programas que uses conexi\u00f3n de red.",
    reinicia_el_equipo_para_aplicar_los_cambios:" Reinicia el equipo para aplicar los cambios.",
    prueba_de_estabilidad:"Prueba de estabilidad",
    latencia_jitter_y_perdida_de_paquetes_contra_un:"Latencia, jitter y p\u00e9rdida de paquetes contra un host",
    muestras:"Muestras",
    errores:"Errores",
    acciones_rapidas_de_rescate:"Acciones r\u00e1pidas de rescate",
    recuperaciones_rapidas_para_fallos_comunes_cada:"Recuperaciones r\u00e1pidas para fallos comunes: cada acci\u00f3n pide confirmaci\u00f3n antes de ejecutarse.",
    programacion_de_gpu_por_hardware_hwschmode_2:" \u00b7 Programaci\u00f3n de GPU por hardware (HwSchMode=2)",
    proteccion_basada_en_virtualizacion_lista_pero_i:" \u00b7 Protecci\u00f3n basada en virtualizaci\u00f3n lista pero inactiva",
    modo_juego:"Modo Juego",
    hags:"HAGS",
    vbs:"VBS",
    reporte_de_diagnostico_exportable:"Reporte de diagn\u00f3stico exportable",
    genera_un_resumen_completo_hardware_s_m_a_r_t_nv:"Genera un resumen completo (hardware, S.M.A.R.T. NVMe, drivers, eventos cr\u00edticos y red) en HTML oscuro 100% offline, JSON o paquete ZIP.",
    nota_breve_del_problema_opcional:"Nota breve del problema (opcional)",
    modo_privacidad_ocultar_usuario_equipo_ip_public:"Modo privacidad: ocultar usuario, equipo, IP p\u00fablica e IP local",
    no_se_pudo_generar_el_reporte_http:"No se pudo generar el reporte (HTTP ",
    se_cerrara_forzosamente:"Se cerrar\u00e1 forzosamente \u00ab",
    guarda_cualquier_trabajo_sin_guardar_antes_de_co:"\u00bb. Guarda cualquier trabajo sin guardar antes de continuar.\n\n\u00bfFinalizar ahora?",
    proceso_finalizado:"Proceso finalizado.",
    modo_juego_ia_activado_plan_alto_rendimiento_app:"\u26a1 Modo Juego / IA activado (plan Alto Rendimiento). Apps cerrables destacadas.",
    plan_equilibrado_restaurado_modo_juego_ia_desact:"\u2713 Plan Equilibrado restaurado: Modo Juego / IA desactivado.",
    no_se_pudo_cambiar_el_plan_de_energia:"No se pudo cambiar el plan de energ\u00eda.",
    agrupar_por_app:"Agrupar por app",
    auto_actualizar_3s:"Auto-actualizar (3s)",
    preparar_ram_para_ia_juego:"Preparar RAM para IA / Juego",
    modo_juego_ia_activo:"Modo Juego / IA activo \u2713",
    activar_modo_juego_ia:"Activar Modo Juego / IA",
    modo_juego_ia_activo_alto_rendimiento_las_apps_c:"\u26a1 Modo Juego / IA activo (Alto Rendimiento): las apps cerrables se han destacado abajo.",
    no_se_detectaron_aplicaciones_pesadas_en_segundo:"No se detectaron aplicaciones pesadas en segundo plano del cat\u00e1logo seguro.",
    pulsa_actualizar_para_inspeccionar_el_uso_de_ram:"Pulsa \u00abActualizar\u00bb para inspeccionar el uso de RAM y CPU en tiempo real.",
    no_se_pudieron_leer_los_procesos:"No se pudieron leer los procesos: ",
    sin_procesos_para_mostrar:"Sin procesos para mostrar.",
    instancias:"Instancias",
    proceso_critico_del_sistema_o_de_dstforge_no_se_pe:"Proceso cr\u00edtico del sistema o de DSTForge: no se permite finalizar.",
    se_reiniciara_el_servicio:"Se reiniciar\u00e1 el servicio \u00ab",
    requiere_privilegios_de_administrador_reiniciar:"). Requiere privilegios de administrador.\n\n\u00bfReiniciar servicio?",
    servicio_reiniciado:"Servicio reiniciado.",
    estado_en_vivo_y_reinicio_rapido_del_catalogo_se:"Estado en vivo y reinicio r\u00e1pido del cat\u00e1logo seguro de servicios del sistema (sin abrir services.msc).",
    sin_privilegios_de_administrador_puedes_consulta:"\u26a0 Sin privilegios de administrador: puedes consultar el estado, pero reiniciar servicios requiere ejecutar DSTForge como administrador.",
    pulsa_actualizar_para_consultar_el_estado_de_los:"Pulsa \u00abActualizar\u00bb para consultar el estado de los servicios clave.",
    no_se_pudieron_consultar_los_servicios:"No se pudieron consultar los servicios: ",
    sin_datos_de_servicios_clave:"Sin datos de servicios clave.",
    en_ejecucion:"En ejecuci\u00f3n",
    inicio:"Inicio: ",
    servicio_del_sistema_windows:"Servicio del sistema Windows",
    windows_protege_el_reinicio_directo_de_este_serv:"Windows protege el reinicio directo de este servicio.",
    requiere_ejecutar_dstforge_como_administrador:"Requiere ejecutar DSTForge como administrador.",
    reiniciar_dstforge_como_administrador_se_abrira_el:"\u00bfReiniciar DSTForge como administrador? Se abrir\u00e1 el aviso de control de cuentas de usuario (UAC) de Windows.",
    entrada_de_las_claves_run_del_registro_hkcu_hklm:"Entrada de las claves Run del Registro (HKCU / HKLM / WOW6432Node)",
    archivo_o_acceso_directo_en_la_carpeta_de_inicio:"Archivo o acceso directo en la carpeta de Inicio (usuario o \u00abTodos los usuarios\u00bb)",
    tarea_del_programador_de_tareas_con_disparador_a:"Tarea del Programador de tareas con disparador \u00abAl iniciar sesi\u00f3n\u00bb",
    ningun_resultado_para_ese_filtro:"Ning\u00fan resultado para ese filtro.",
    no_hay_entradas_de_inicio_automaticas:"No hay entradas de inicio autom\u00e1ticas.",
    sin_datos_del_gestor_de_inicio:"Sin datos del gestor de inicio.",
    no_se_pudo_leer_el_inicio_automatico:"No se pudo leer el inicio autom\u00e1tico: ",
    es_una_tarea_del_programador_de_tareas_con_dispa:"\u00bb es una tarea del Programador de tareas con disparador \u00abAl iniciar sesi\u00f3n\u00bb: deshabilitarla impedir\u00e1 que se ejecute al iniciar la sesi\u00f3n.\n\n",
    la_accion_es_reversible_dstforge_registra_el_cambi:"La acci\u00f3n es REVERSIBLE: DSTForge registra el cambio en dstforge_startup_backup.json y podr\u00e1s reactivarla con \u00abHabilitar\u00bb.\n\n",
    es_una_entrada_del_ambito_sistema_hklm_afecta_al:"\u00bb es una entrada del \u00e1mbito Sistema (HKLM): afecta al inicio de todos los usuarios del equipo.\n\n",
    dstforge_guarda_un_respaldo_exacto_en_dstforge_start:"DSTForge guarda un respaldo exacto en dstforge_startup_backup.json, por lo que podr\u00e1s revertirlo m\u00e1s tarde con \u00abHabilitar\u00bb.\n\n",
    deshabilitar_de_todos_modos:"\u00bfDeshabilitar de todos modos?",
    deshabilitando:"Deshabilitando\u2026",
    habilitando:"Habilitando\u2026",
    quote_open:"\u00ab",
    quote_close:"\u00bb",
    sin_buscar_todavia:"sin buscar todav\u00eda",
    todo_actualizado:"todo actualizado",
    el_id_viene_truncado_en_la_tabla_de_winget_no_se:"El ID viene truncado en la tabla de winget (\u2026): no se puede usar para actualizar. Pulsa \u00abBuscar actualizaciones\u00bb para obtener el ID completo.",
    ya_hay_una_cola_de_actualizacion_en_ejecucion:"Ya hay una cola de actualizaci\u00f3n en ejecuci\u00f3n",
    seleccionar_para_actualizar:"Seleccionar para actualizar",
    actualizar_quote:"Actualizar \u00ab",
    a_la_version:"\u00bb a la versi\u00f3n ",
    winget_missing:"winget no est\u00e1 disponible en este equipo.",
    buscar_actualizaciones:"Buscar actualizaciones",
    buscando:"Buscando\u2026",
    actualizar_seleccionados:"Actualizar seleccionados (",
    actualizar_seleccionados_2:"Actualizar seleccionados",
    progreso_de_instalacion:"Progreso de instalaci\u00f3n",
    cola_detenida_tras_el_paquete_en_curso:" \u00b7 cola detenida tras el paquete en curso",
    con_error:" con error",
    punto_duracion:" \u00b7 duraci\u00f3n ",
    el_paquete_esta_instalado_en_el_ambito_de_usuari:"El paquete est\u00e1 instalado en el \u00e1mbito de usuario y no pudo actualizarse desde el modo administrador.",
    error_en_la_cola:"\u26a0 Error en la cola: ",
    version_no_determinada:"\u26a0 Winget no pudo determinar la versión instalada (típico en Roblox). Prueba a actualizar desde la Microsoft Store o reinstala la aplicación.",
    copiar_comando:"Copiar comando",
    microsoft_store_no_respondio_a_tiempo_listado:"\u2139 Microsoft Store no respondi\u00f3 a tiempo: listado ",
    obtenido_solo_de_la_fuente_winget:"obtenido solo de la fuente \u00abwinget\u00bb",
    winget_no_disponible_en_este_equipo:"winget no disponible en este equipo.",
    winget_fallo:"winget fall\u00f3.",
    timeout_al_consultar_winget_la_respuesta_tardo:"\u26a0 Timeout al consultar winget: la respuesta tard\u00f3 ",
    mas_de:"m\u00e1s de ",
    s_intentalo_de_nuevo:" s. Int\u00e9ntalo de nuevo.",
    error_al_consultar_winget:"\u26a0 Error al consultar winget: ",
    error_al_iniciar_la_actualizacion:"\u26a0 Error al iniciar la actualizaci\u00f3n: ",
    error_al_detener_la_cola:"\u26a0 Error al detener la cola: ",
    consultando_catalogo:"consultando cat\u00e1logo\u2026",
    catalogo_no_cargado:"cat\u00e1logo no cargado",
    juegos_y_streaming:"Juegos y streaming",
    ya_hay_una_cola_en_ejecucion:"Ya hay una cola en ejecuci\u00f3n",
    ultima_version_oficial:"\u00bb (\u00faltima versi\u00f3n oficial).",
    instalar_quote:"Instalar \u00ab",
    cola_detenida_tras_la_app_en_curso:" \u00b7 cola detenida tras la app en curso",
    app_s_instaladas:" app instalada\u00a71\u00a7 apps instaladas",
    error_en_la_instalacion:"\u26a0 Error en la instalaci\u00f3n: ",
    tu_carpeta_de_descargas:"tu carpeta de Descargas",
    no_se_pudo_abrir_la_carpeta:"\u26a0 No se pudo abrir la carpeta: ",
    se_instalaran:"Se instalar\u00e1n ",
    app_s_con_winget_ultima_version_oficial_en_silen:" app(s) con winget (\u00faltima versi\u00f3n oficial, en silencio):\n\n",
    simulacion_dry_run_no_se_instalo_nada:"Simulaci\u00f3n (DRY_RUN): no se instal\u00f3 nada.",
    error_al_iniciar_la_instalacion:"\u26a0 Error al iniciar la instalaci\u00f3n: ",
    con_driver_antiguo_18_meses:" con driver antiguo (>18 meses)",
    componente_s_inventariado_s:" componente(s) inventariado(s)",
    energia_arranque:"Energ\u00eda y arranque",
    consultando_los_planes_de_energia:"Consultando los planes de energ\u00eda\u2026",
    no_se_pudo_leer_la_configuracion_de_energia:"\u26a0 No se pudo leer la configuraci\u00f3n de energ\u00eda: ",
    desbloquear_maximo_rendimiento:"Desbloquear M\u00e1ximo rendimiento",
    anade_el_plan_oculto_maximo_rendimiento_ultimate:"A\u00f1ade el plan oculto \u00abM\u00e1ximo rendimiento\u00bb (Ultimate Performance) del equipo.",
    maximo_rendimiento_disponible:"M\u00e1ximo rendimiento disponible",
    el_plan_maximo_rendimiento_ultimate_performance:"El plan \u00abM\u00e1ximo rendimiento\u00bb (Ultimate Performance) ya est\u00e1 disponible en este equipo.",
    no_se_pudieron_listar_los_planes:"No se pudieron listar los planes: ",
    desactivar_hibernacion:"Desactivar hibernaci\u00f3n",
    habilitar_hibernacion:"Habilitar hibernaci\u00f3n",
    desactivar_inicio_rapido:"Desactivar inicio r\u00e1pido",
    activar_inicio_rapido:"Activar inicio r\u00e1pido",
    sin_privilegios_de_administrador_los_cambios_de:"\u26a0 Sin privilegios de administrador: los cambios de energ\u00eda y de inicio r\u00e1pido pueden fallar.",
    se_volvera_a_crear:" (se volver\u00e1 a crear).",
    se_liberara_al_desactivarla:" (se liberar\u00e1 al desactivarla).",
    se_habilitara_la_hibernacion_powercfg_h_on:"Se habilitar\u00e1 la hibernaci\u00f3n (powercfg /h on).",
    se_desactivara_la_hibernacion_y_se_eliminara_c_h:"Se desactivar\u00e1 la hibernaci\u00f3n y se eliminar\u00e1 C:\\hiberfil.sys.",
    crea_y_consulta_los_puntos_de_restauracion_de_wi:"Crea y consulta los puntos de restauraci\u00f3n de Windows (Protecci\u00f3n del sistema).",
    creando_punto_de_restauracion:"Creando punto de restauraci\u00f3n\u2026",
    p_ej_antes_de_actualizar_drivers:"p. ej. \u00abAntes de actualizar drivers\u00bb",
    crea_en_un_clic_el_punto_dstforge_respaldo_tipo_mo:"Crea en un clic el punto \u00abDSTForge Respaldo\u00bb (tipo MODIFY_SETTINGS) antes de tocar ajustes profundos. Requiere administrador.",
    consultando_los_puntos_de_restauracion:"Consultando los puntos de restauraci\u00f3n\u2026",
    no_se_pudieron_leer_los_puntos:"\u26a0 No se pudieron leer los puntos: ",
    sin_datos_de_espacio_ejecuta_dstforge_como_adminis:"sin datos de espacio (ejecuta DSTForge como administrador para verlos)",
    proteccion_sin_espacio_asignado:"Protecci\u00f3n del sistema desactivada o sin espacio de copias asignado",
    no_hay_puntos_de_restauracion_disponibles:"No hay puntos de restauraci\u00f3n disponibles.",
    error_al_sondear_la_creacion_del_punto:"\u26a0 Error al sondear la creaci\u00f3n del punto: ",
    se_creara_el_punto_de_restauracion_dstforge_respal:"Se crear\u00e1 el punto de restauraci\u00f3n \u00abDSTForge Respaldo\u00bb (tipo MODIFY_SETTINGS).\n\n\u00bfContinuar?",
    respaldo_rapido_dstforge:"Respaldo r\u00e1pido \u00abDSTForge\u00bb",
    devuelve_todos_los_ajustes_al_estado_exacto_ante:"Devuelve todos los ajustes al estado exacto anterior (seg\u00fan dstforge_tweaks_backup.json).",
    cambios_practicos_y_reversibles_cada_ajuste_resp:"Cambios pr\u00e1cticos y reversibles: cada ajuste respalda su estado original exacto en dstforge_tweaks_backup.json antes del primer cambio.",
    consultando_el_estado_de_los_ajustes:"Consultando el estado de los ajustes\u2026",
    no_se_pudo_leer_el_estado_de_los_ajustes:"\u26a0 No se pudo leer el estado de los ajustes: ",
    requiere_reiniciar_el_sistema:"Requiere reiniciar el sistema",
    el_surte_efecto_tras_reiniciar_el_equipo:"El surte efecto tras reiniciar el equipo.",
    requiere_reiniciar_explorer:"Requiere reiniciar Explorer",
    reinicia_explorer_exe_para_que_surta_efecto:"Reinicia explorer.exe para que surta efecto.",
    escribir_esta_directiva_requiere_privilegios_de:"Escribir esta directiva requiere privilegios de administrador.",
    estado_original_respaldado_en_dstforge_tweaks_back:"Estado original respaldado en dstforge_tweaks_backup.json",
    reiniciar_explorer_ahora:"Reiniciar Explorer ahora",
    reinicia_explorer_exe_ya_para_que_el_menu_contex:"Reinicia explorer.exe ya para que el menu contextual clasico surta efecto.",
    sin_privilegios_de_administrador_algunas_directi:"\u26a0 Sin privilegios de administrador: algunas directivas (p. ej. telemetr\u00eda o HAGS en HKLM) pueden fallar al escribirlas.",
    peticion_rechazada_por_seguridad_origen_contenid:"\u00bb: petici\u00f3n rechazada por seguridad (origen/contenido no permitido); no es un problema de permisos.",
    sesion_caducada_recarga_la_pagina_e_intentalo_de:"\u00bb: sesi\u00f3n caducada; recarga la p\u00e1gina e int\u00e9ntalo de nuevo.",
    se_restauraran_los_valores_originales_de_todos_l:"Se restaurar\u00e1n los valores ORIGINALES de todos los ajustes modificados (seg\u00fan dstforge_tweaks_backup.json): se eliminar\u00e1n los valores o claves que no exist\u00edan antes.\n\n\u00bfContinuar?",
    desactivar:"Desactivar",
    activar:"Activar",
    comprobando:"Comprobando\u2026",
    comprobar_instaladas:"Comprobar instaladas",
    solo_apps_opcionales_de_un_catalogo_cerrado_copi:"Solo apps opcionales de un cat\u00e1logo cerrado (Copilot, Bing News, Solitaire\u2026). Nunca se incluye nada cr\u00edtico del sistema (Edge WebView2, Microsoft Store, Seguridad de Windows, Calculadora). Toda app puede reinstalarse en cualquier momento desde la Microsoft Store.",
    abrir_ficha_oficial:"Abrir ficha oficial",
    pulsa_comprobar_instaladas_para_ver_que_apps_del:"Pulsa \u00abComprobar instaladas\u00bb para ver qu\u00e9 apps del cat\u00e1logo hay en este equipo.",
    no_se_pudo_comprobar_las_apps_instaladas:"\u26a0 No se pudo comprobar las apps instaladas: ",
    version:" \u00b7 versi\u00f3n ",
    desinstalar_quote:"Se desinstalar\u00e1 \u00ab",
    puedes_reinstalarla_en_cualquier_momento_con_rei:"Puedes reinstalarla en cualquier momento con \u00abReinstalar\u00bb o desde la Microsoft Store.\n\n",
    reinstalar_quote:"Se reinstalar\u00e1 \u00ab",
    ejecucion_silenciosa_winget_registro_appx_ficha:"\u00bb (ejecuci\u00f3n silenciosa: winget \u2192 registro AppX \u2192 ficha de Store).\n\nPuede tardar unos minutos.\n\n\u00bfContinuar?",
    datos_respaldos:"Datos y respaldos",
    consultando_la_carpeta_de_datos:"Consultando la carpeta de datos\u2026",
    no_se_pudo_leer_la_carpeta_de_datos:"\u26a0 No se pudo leer la carpeta de datos: ",
    modo_portable_los_datos_viven_junto_al_ejecutabl:"Modo portable: los datos viven junto al ejecutable (portable.flag o datos heredados).",
    modo_appdata_los_datos_viven_en_localappdata_sys:"Modo AppData: los datos viven en %LOCALAPPDATA%\\DSTForge.",
    abrir_carpeta_de_datos:"Abrir carpeta de datos",
    zip_ligero_con_las_configs_json_md_de_opencode_y:"ZIP ligero con las configs JSON/MD de OpenCode y Strata ",
    nunca_modelos_gguf_readme_con_los_comandos_para:"(nunca modelos .gguf) + README con los comandos para reinstalar tras ",
    ocultar_registro_de_cambios:"Ocultar registro de cambios",
    ver_registro_de_cambios:"Ver registro de cambios",
    deshacer_todo_lo_que_toco_dstforge:"Deshacer todo lo que toc\u00f3 DSTForge",
    deshaciendo:"Deshaciendo\u2026",
    carpeta_de_datos_abierta_en_el_explorador:"\u2713 Carpeta de datos abierta en el Explorador.",
    no_se_pudieron_exportar_los_respaldos_http:"No se pudieron exportar los respaldos (HTTP ",
    no_se_pudo_respaldar_la_config_de_ia_http:"No se pudo respaldar la config de IA (HTTP ",
    error_del_servidor:"error del servidor",
    log_titulo:"Registro de cambios (\u00faltimas acciones de DSTForge)",
    cargando_registro:"Cargando registro\u2026",
    no_se_pudo_leer_el_registro:"\u26a0 No se pudo leer el registro: ",
    todavia_no_hay_registro_de_cambios_dstforge_aun_no:"Todav\u00eda no hay registro de cambios: DSTForge a\u00fan no ha ejecutado ninguna acci\u00f3n que se registre.",
    abrir_carpeta_en_appdata:"Abrir carpeta en AppData",
    copiar_registro:"Copiar registro",
    copiado:"Copiado",
    error_al_copiar_el_registro:"No se pudo copiar el registro",
    registro_vacio:"(registro vac\u00edo)",
    se_restauraran_los_valores_originales_de_todos_l_2:"Se restaurar\u00e1n los valores ORIGINALES de todos los ajustes modificados por DSTForge y se rehabilitar\u00e1n las entradas de inicio que DSTForge deshabilit\u00f3 (seg\u00fan sus respaldos JSON).\n\n\u00bfContinuar?",
    error_al_escanear:"Error al escanear",
    escribe_una_ruta_de_carpeta_primero:"Escribe una ruta de carpeta primero.",
    ruta_no_indicada:"Ruta no indicada",
    servicios_clave_de_windows:"Servicios clave de Windows",
    act_no_runs_note:"Sin ejecuciones de actualizaci\u00f3n todav\u00eda: marca programas y pulsa \u00abActualizar seleccionados\u00bb, o usa el bot\u00f3n \u00abActualizar\u00bb de cada fila.",
    act_stopping_app:"Deteniendo tras la app en curso\u2026",
    diag_title:"Estado r\u00e1pido del sistema",
    gaming_btn:"Actualizar",
    diag_loading:"Consultando el estado del sistema\u2026",
    diag_err:"No se pudo leer el estado del sistema: ",
    diag_ram:"Memoria RAM",
    bateria:"Bater\u00eda",
    ev_title:"Visor de errores cr\u00edticos (BSOD / TDR / Kernel-Power)",
    ev_sub:"\u00daltimos eventos 41 / 1001 / 4101 / 6008 de los registros System y Application.",
    ev_loading:"Consultando el visor de eventos\u2026",
    ev_err:"No se pudo consultar el visor de eventos: ",
    ev_empty:"Sin errores cr\u00edticos recientes",
    gaming_sub:"Configuraci\u00f3n gaming del equipo (solo lectura): Modo Juego, HAGS y VBS / Aislamiento de n\u00facleo. Para cambiarlos usa \u00abAjustes de Windows 11\u00bb.",
    gaming_err:"\u26a0 No se pudo leer el estado gaming: ",
    admin_perm_title:"Permisos de administrador",
    reiniciar_admin_btn:"Reiniciar como administrador",
    admin_std_note:"DSTForge se est\u00e1 ejecutando en modo est\u00e1ndar. Al reiniciar como administrador se abrir\u00e1 el aviso de control de cuentas de usuario (UAC) de Windows; puedes seguir us\u00e1ndolo sin elevaci\u00f3n.",
    ambito_sistema_tip:"Entrada del Registro HKLM: afecta a todos los usuarios del equipo.",
    ambito_sistema:"Sistema",
    ambito_usuario_tip:"Entrada del Registro HKCU: solo afecta al usuario actual.",
    ambito_usuario:"Usuario",
    inicio_title:"Programas al iniciar Windows",
    inicio_buscar_ph:"Buscar por nombre o comando\u2026",
    inicio_admin_note:"\u26a0 Sin privilegios de administrador: las entradas del \u00e1mbito \u00abSistema\u00bb (claves HKLM del Registro, carpetas de Inicio de todos los usuarios y tareas del Programador de tareas) pueden requerir administrador para deshabilitarse o habilitarse.",
    programa_th:"Programa",
    ambito_th:"\u00c1mbito",
    origen_th:"Origen",
    comando_th:"Comando",
    estado_th:"Estado",
    accion_th:"Acci\u00f3n",
    inicio_loading:"Consultando las entradas de inicio\u2026",
    // v2.4: gestor del Programador de tareas (tarjeta de la pestaña Sistema).
    tareas_title:"Programador de tareas",
    tareas_buscar_ph:"Buscar por nombre o autor\u2026",
    tareas_solo_activas:"Solo activas",
    tareas_todas:"Todas",
    tareas_mostrar_windows:"Mostrar tareas de Windows (solo lectura)",
    tareas_actualizar:"Actualizar",
    tareas_loading:"Consultando las tareas programadas\u2026",
    tareas_no_data:"Sin datos: pulsa «Actualizar».",
    tareas_empty:"No hay tareas programadas para este filtro.",
    tareas_err:"No se pudo listar las tareas programadas: ",
    tareas_nombre_th:"Nombre",
    tareas_ruta_th:"Ruta",
    tareas_autor_th:"Autor",
    tareas_ultima_ejec_th:"\u00daltima ejecuci\u00f3n",
    tareas_resultado_th:"Resultado",
    tareas_habilitar:"Habilitar",
    tareas_deshabilitar:"Deshabilitar",
    tareas_solo_lectura:"Solo lectura",
    tareas_estado_ready:"Lista",
    tareas_estado_running:"En ejecuci\u00f3n",
    tareas_estado_disabled:"Deshabilitada",
    tareas_sistema_tip:"Tarea del n\u00facleo de Windows: solo lectura.",
    tareas_admin_tip:"Esta tarea suele requerir Modo administrador.",
    tareas_resultado_ok_tip:"\u00daltima ejecuci\u00f3n correcta (c\u00f3digo 0).",
    tareas_admin_note:"\u26a0 Sin privilegios de administrador: habilitar o deshabilitar algunas tareas puede requerir elevar DSTForge a Modo administrador.",
    tareas_confirm_des:"\u00bfDeshabilitar la tarea «{n}» de {r}?\nEl estado previo se guarda en {f} y el cambio es 100% reversible.",
    tareas_contador:"tarea(s)",
    tareas_resultado_ejec_tip:"la tarea se est\u00e1 ejecutando en este momento",
    tareas_resultado_pendiente_tip:"la tarea no se ha ejecutado todav\u00eda",
    discos_crit_alert:"\u26a0 Alerta cr\u00edtica NVMe (0x",
    discos_crit_tail:"): revisa el estado y respalda tus datos.</div>",
    discos_smart_src_tip:"Fuente de las m\u00e9tricas SMART",
    discos_operativo:"Operativo: ",
    discos_smart_nodata:"\u2139 Sin m\u00e9tricas SMART: leer los sensores de los discos requiere ejecutar DSTForge como administrador.",
    discos_title:"Salud de discos f\u00edsicos",
    discos_loading:"Consultando la salud de los discos f\u00edsicos\u2026",
    discos_no_data:"Sin datos: pulsa \u00abActualizar\u00bb.",
    discos_err:"No se pudo leer la salud de los discos: ",
    discos_none:"No se devolvieron discos f\u00edsicos.",
    mant_title:"Mantenimiento y reparaci\u00f3n de Windows (SFC / DISM)",
    winsxs_admin_note:"\u26a0 SFC y DISM requieren privilegios de administrador: ejecuta DSTForge como administrador para lanzar estas tareas.",
    run_btn:"Ejecutar",
    running_prefix:"En ejecuci\u00f3n: ",
    task_label:"Tarea \u00ab",
    task_done_code:"\u00bb finalizada \u2014 c\u00f3digo ",
    mant_no_data:"Sin datos de mantenimiento a\u00fan.",
    copy_out_btn:"Copiar salida",
    winsat_title:"Evaluaci\u00f3n de rendimiento de Windows \u2014 WinSAT",
    winsat_desc:"Puntuaciones guardadas por la \u00faltima evaluaci\u00f3n completa de Windows (<span class=\"cmd-inline\">winsat formal</span>). El \u00edndice base (WinSPR) es el valor de la componente m\u00e1s baja; la calificaci\u00f3n central es la media de las 5 sub-puntuaciones.",
    winsat_admin:"\u26a0 Sin privilegios de administrador: puedes consultar las puntuaciones, pero lanzar una nueva evaluaci\u00f3n requiere elevaci\u00f3n.",
    winsat_spr:"\u00cdndice base Windows (WinSPR): ",
    winsat_saving:"Consultando las puntuaciones guardadas de WinSAT\u2026",
    winsat_no_eval:"Windows a\u00fan no tiene ninguna evaluaci\u00f3n registrada (o la \u00faltima no puntu\u00f3 ninguna componente). Pulsa \u00abEjecutar evaluaci\u00f3n (winsat formal)\u00bb para generar una.",
    winsat_running:"En ejecuci\u00f3n: winsat formal \u2014 se actualiza solo al terminar",
    winsat_done:"Evaluaci\u00f3n WinSAT finalizada \u2014 duraci\u00f3n ",
    winsat_aria:"Calificaci\u00f3n media WinSAT",
    winsxs_title:"Componentes obsoletos de Windows (WinSxS)",
    winsxs_desc:"Ejecuta en segundo plano <span class=\"cmd-inline\">DISM /Online /Cleanup-Image /StartComponentCleanup</span> para eliminar componentes sustituidos del almac\u00e9n de componentes de Windows. Puede tardar varios minutos y requiere privilegios de administrador. DISM calcula \u00e9l mismo qu\u00e9 espacio es recuperable.",
    winsxs_safe_note:"\u2139 Limpieza profunda segura: DSTForge nunca toca cookies, contrase\u00f1as ni sesiones de navegadores; solo cach\u00e9s regenerables, la Papelera y los componentes que t\u00fa decidas.",
    winsxs_running:"En ejecuci\u00f3n: limpieza de componentes obsoletos (WinSxS)",
    winsxs_done:"Tarea \u00abWinSxS\u00bb finalizada \u2014 c\u00f3digo ",
    act_title:"Actualizaciones disponibles",
    act_desconocidas_tip:"Incluye los paquetes cuya versi\u00f3n instalada winget no conoce (aparecen como \u00abUnknown\u00bb/\u00abDesconocida\u00bb)",
    act_mostrar_desconocidas:"Mostrar versiones desconocidas",
    act_buscar_ph:"Buscar programa o ID\u2026",
    act_chk_todo_tip:"Seleccionar todo lo visible (los IDs truncados no se incluyen)",
    actual_th:"Actual",
    disponible_th:"Disponible",
    act_stopping_pkg:"Deteniendo tras el paquete en curso\u2026",
    copiar_cmd_tip:"Copiar el comando al portapapeles",
    copy_cmd_btn:"Copiar comando",
    rec_title:"Instalar apps recomendadas",
    rec_btn_tip:"Instala las apps marcadas con winget (\u00faltima versi\u00f3n oficial, en silencio)",
    rec_btn:"Instalar seleccionadas",
    rec_catalog_note:"Apps oficiales instaladas con winget (\u00faltima versi\u00f3n, en silencio). El backend solo acepta los IDs de este cat\u00e1logo cerrado: marca las que quieras y pulsa \u00abInstalar seleccionadas\u00bb.",
    rec_loading:"Consultando el cat\u00e1logo de apps recomendadas\u2026",
    rec_winget_nodrv:"winget no disponible: instalaci\u00f3n de apps no posible.",
    drv_no_version:"Sin versi\u00f3n",
    drv_win_connection_tip:"Conexi\u00f3n de Windows",
    drv_bios_note:"\u26a0 Actualiza el BIOS solo desde el portal oficial del fabricante, con el equipo alimentado de forma estable y sin interrumpir el proceso.",
    drv_loading:"Analizando hardware: consulta local \u00fanica de GPU, placa base, BIOS, red, audio y discos\u2026",
    drv_hint:"Pulsa \u00abAnalizar hardware\u00bb para consultar versiones de drivers y firmware (solo lectura: no se descarga nada).",
    drv_empty_inv:"El inventario no devolvi\u00f3 componentes reconocibles.",
    drv_title:"Auditor de drivers y firmware (enlaces oficiales)",
    drv_open_tip:"Abrir el portal oficial del fabricante en el navegador predeterminado",
    drv_note:"\u2139 DSTForge solo consulta versiones locales y enlaza a portales oficiales del fabricante; nunca descarga ni flashea drivers o BIOS autom\u00e1ticamente.",
    bloat_quitar_tail:". Puedes reinstalarla en cualquier momento con \u00abReinstalar\u00bb o desde la Microsoft Store.\">Quitar</button>",
    rec_amdnr_saved:"\u2713 AMDNR Launcher est\u00e1 guardado en <b>",
    rec_amdnr_saved_tail:"</b> (ra\u00edz de Descargas, sin subcarpetas).",
    td_vacio_tracert:"Consultando las conexiones TCP\u2026",
    td_vacio_conexiones:"Sin datos de conexiones.",
    td_vacio_filtro:"Ninguna conexi\u00f3n coincide con el filtro.",
    http_invalida:"Respuesta no v\u00e1lida del servidor (HTTP ",
    err403_admin_pfx:"\u26a0 Requiere privilegios de administrador: ",
    err403_origen_pfx:"\u26a0 Petici\u00f3n rechazada por seguridad (origen/contenido no permitido): ",
    err403_token:"\u26a0 Sesi\u00f3n no v\u00e1lida o caducada: recarga la p\u00e1gina e int\u00e9ntalo de nuevo.",
    err403_sin_admin_pfx:"\u26a0 Sin privilegios de administrador: ",
    smart_alerta:"Alerta",
    disk_usados_sep:" usados \u00b7 ",
    disk_libres_de:" libres de ",
    of_sep:" de ",
    restantes_close:" restantes)",
    ia_auditor_sub:"Descargas incompletas, shards hu\u00e9rfanos y m\u00faltiples cuantizaciones \u2014 solo informativo; enviar a la Papelera es recuperable",
    descargas_incompletas:"Descargas incompletas",
    variantes_pfx:"Variantes: ",
    enviar_pfx:"Env\u00edar ",
    enviando:"Enviando\u2026",
    fallo_desconocido:"fallo desconocido",
    antiguedad:"antig\u00fcedad",
    red_info_sub:"Adaptador de red activo y configuraci\u00f3n IP",
    puerta_enlace:"Puerta de enlace",
    conectado:"Conectado",
    rounds_suffix:" ronda(s).",
    restaurando:"Restaurando\u2026",
    aplicando:"Aplicando\u2026",
    conexiones_suffix:" conexiones",
    destino_lbl:"Destino:",
    probar_btn:"Probar",
    ejecutando:"Ejecutando\u2026",
    usados_de:" usados de ",
    nucleos_logicos:" n\u00facleos l\u00f3gicos \u00b7 ",
    carga_instantanea:"carga instant\u00e1nea (muestreo de 0,4 s)",
    encendido:"Encendido",
    procesos_campo:"Procesos",
    descargando:"Descargando",
    pct_desconocido:"Porcentaje desconocido",
    consultando_procesos:"Consultando procesos activos\u2026",
    cerrando:"Cerrando\u2026",
    protegido:"Protegido",
    finalizar_proceso:"Finalizar",
    reiniciando:"Reiniciando\u2026",
    close_paren_pfx:"\u00bb (",
    consultando_servicios:"Consultando servicios de Windows\u2026",
    filtro_tareas:"Tareas",
    inicio_deshabilitar:"Deshabilitar",
    inicio_habilitar:"Habilitar",
    mant_confirm_tail:") puede tardar varios minutos en completarse.\n\n",
    no_cierres_dstforge:"No cierres DSTForge mientras se ejecuta. \u00bfContinuar?",
    lanzando:"Lanzando\u2026",
    mant_error_iniciar:"Error al iniciar el mantenimiento: ",
    winsxs_error_iniciar:"Error al iniciar la limpieza de WinSxS: ",
    bloat_confirm_tail:").\n\n",
    evaluando:"Evaluando\u2026",
    winsat_eval_now:"Ejecutar evaluaci\u00f3n (winsat formal)",
    winsat_no_data:"Sin datos de WinSAT a\u00fan.",
    winsat_err:"No se pudo leer Win32_WinSAT: ",
    winsat_hide_details:"Ocultar detalles \u25b4",
    winsat_show_details:"Ver m\u00e1s detalles \u25be",
    winsat_confirm_l1:"Evaluaci\u00f3n de rendimiento de Windows (winsat formal)\\n\\n",
    winsat_confirm_l2:"Lanza la evaluaci\u00f3n completa de rendimiento en segundo plano.\\n\\n",
    winsat_confirm_l3:"\u00b7 Tarda entre 1 y 3 minutos (m\u00e1s en equipos lentos).\\n",
    winsat_confirm_l4:"\u00b7 Requiere privilegios de administrador.\\n",
    winsat_confirm_l5:"\u00b7 No cierres DSTForge mientras se ejecuta; las puntuaciones se actualizan al terminar.\\n\\n",
    winsat_error_iniciar:"Error al iniciar la evaluaci\u00f3n WinSAT: ",
    winsxs_confirm_l1:"Limpieza de componentes obsoletos de Windows (WinSxS)\n\n",
    winsxs_confirm_l2:"DISM /Online /Cleanup-Image /StartComponentCleanup elimina componentes sustituidos del almac\u00e9n de componentes. Puede tardar varios minutos (incluso m\u00e1s de una hora en sistemas con muchas actualizaciones acumuladas).\n\n",
    winsxs_confirm_l3:"No cierres DSTForge mientras se ejecuta. Se requiere administrador.\n\n",
    winget_no_disponible:"winget no disponible",
    consultando_winget:"consultando winget\u2026",
    act_1_disponible:"1 disponible",
    act_disponibles:" disponible(s)",
    act_mostrando:" \u00b7 mostrando ",
    act_truncated_id:"ID truncado",
    act_no_list:"Pulsa \u00abBuscar actualizaciones\u00bb para consultar winget.",
    act_all_up_to_date:"No hay actualizaciones disponibles: todo al d\u00eda.",
    act_no_match:"Ning\u00fan programa coincide con el filtro actual.",
    unidad_paquetes:"paquetes",
    progreso_actualizaciones:"Progreso de actualizaciones",
    procesados_suffix:" procesados",
    deteniendo_ellipsis:"Deteniendo\u2026",
    detener_cola:"Detener cola",
    cancelada:"Cancelada",
    completada:"Completada",
    instalados_suffix:" instalados",
    actualizados_suffix:" actualizados",
    fallo:"FALLO",
    rec_winget_missing:"winget no est\u00e1 disponible en este equipo: no se puede instalar nada del cat\u00e1logo.",
    rec_catalog_err:"El cat\u00e1logo no se ha podido cargar.",
    instalar_seleccionadas_pfx:"Instalar seleccionadas (",
    rec_winget_err:"\u26a0 winget no est\u00e1 disponible en este equipo.",
    rec_catalog_err_pfx:"\u26a0 Error al cargar el cat\u00e1logo: ",
    drv_inventory_err:"No se pudo obtener el inventario: ",
    drv_gpu:"Tarjeta gr\u00e1fica (GPU)",
    drv_placa_bios:"Placa base y BIOS",
    drv_red_audio:"Red y audio",
    drv_almacenamiento:"Almacenamiento (firmware)",
    drv_analyzing:"Analizando\u2026",
    drv_analyze:"Analizar hardware",
    drv_inv_err2:"No se pudo consultar el inventario de hardware.",
    drv_timeout:"\u26a0 Timeout al consultar el inventario de hardware. Int\u00e9ntalo de nuevo.",
    apps_procesadas:" apps procesadas",
    instaladas_suffix:" instaladas",
    activada:"activada",
    desactivada:"desactivada",
    ocupa_actualmente:"\n\nOcupa actualmente ",
    rest_title:"Puntos de restauraci\u00f3n",
    tweaks_title:"Ajustes de Windows 11",
    tweak_err_admin_tail:"\u00bb: requiere privilegios de administrador (escribe directivas en HKLM). ",
    tweak_err_tail:"\u00bb: ",
    carga_cpu:"Carga de CPU",
    act_truncated:"truncado",
    act_winget_loading:"Consultando winget (winget upgrade --include-unknown)\u2026",
    err_quote_open:"\u26a0 \u00ab",
    probando:"Probando\u2026",
    cat_interfaz:"Interfaz",
    cat_privacidad:"Privacidad",
    cat_rendimiento:"Rendimiento",
    cat_windows_ai:"Windows AI",
    dns_origen_estatico:"Est\u00e1tico",
    dns_origen_estatico_manual:"Est\u00e1tico (manual)",
    drv_al_dia:"Al d\u00eda",
    drv_antiguo:"Antiguo (>18 m)",
    drv_reciente:"Reciente",
    ev_cat_apagado:"Apagado inesperado",
    ev_cat_error_critico:"Error cr\u00edtico del sistema",
    ev_cat_kernelpower:"Kernel-Power",
    ev_cat_sistema:"Evento del sistema",
    ev_cat_tdr:"Reinicio del driver de pantalla (TDR)",
    ev_exp_1001:"Fallo cr\u00edtico registrado (BSOD/BugCheck o informe de error de Windows).",
    ev_exp_41:"El equipo se reinici\u00f3 de forma inesperada: corte de energ\u00eda, apagado forzado o p\u00e1nico sin volcado.",
    ev_exp_4101:"El driver de pantalla dej\u00f3 de responder y Windows lo reinici\u00f3 (TDR): la pantalla parpade\u00f3 o se congel\u00f3 un instante.",
    ev_exp_6008:"El registro de eventos indica que el sistema se apag\u00f3 de forma inesperada.",
    ev_exp_default:"Evento cr\u00edtico registrado en el visor de eventos.",
    ev_sev_advertencia:"advertencia",
    ev_sev_critica:"cr\u00edtica",
    inicio_activo:"Activo",
    inicio_deshabilitado:"Deshabilitado",
    mrc_dism_check_d:"Comprobaci\u00f3n r\u00e1pida del registro de la imagen: detecta da\u00f1os conocidos en segundos.",
    mrc_dism_check_t:"Revisi\u00f3n r\u00e1pida de imagen",
    mrc_dism_restore_d:"Repara la imagen del sistema usando Windows Update. Puede tardar varios minutos.",
    mrc_dism_restore_t:"Reparar imagen del sistema",
    mrc_dism_scan_d:"Explora la imagen del sistema completa en busca de componentes da\u00f1ados (m\u00e1s lenta).",
    mrc_dism_scan_t:"Escaneo profundo de imagen",
    mrc_limpiar_cache_iconos_c:"Se borrar\u00e1 la cach\u00e9 de iconos y miniaturas; se regenerar\u00e1 sola al recargar el Escritorio.\n\n\u00bfContinuar?",
    mrc_limpiar_cache_iconos_d:"Borra la cach\u00e9 de iconos y miniaturas corruptas (iconcache_*.db / thumbcache_*.db).",
    mrc_limpiar_cache_iconos_t:"Limpiar cach\u00e9 de iconos",
    mrc_purgar_ram_standby_c:"Se purgar\u00e1 la cach\u00e9 de memoria standby para liberar RAM sin cerrar aplicaciones.\n\nRequiere privilegios de administrador.\n\n\u00bfContinuar?",
    mrc_purgar_ram_standby_d:"Limpia la memoria standby de Windows (NtSetSystemInformation) sin cerrar ninguna aplicaci\u00f3n e informa de los MB liberados. Requiere administrador.",
    mrc_purgar_ram_standby_t:"Purgar RAM standby",
    mrc_purgar_windows_update_c:"Se detendr\u00e1 Windows Update, se borrar\u00e1 la cach\u00e9 de descargas y el servicio se reiniciar\u00e1. Requiere privilegios de administrador.\n\n\u00bfContinuar?",
    mrc_purgar_windows_update_d:"Vac\u00eda SoftwareDistribution\\Download parando wuauserv (repara descargas atascadas). Requiere administrador.",
    mrc_purgar_windows_update_t:"Purgar cach\u00e9 de Windows Update",
    mrc_reiniciar_audio_c:"Se reiniciar\u00e1n los servicios de audio del sistema. Requiere privilegios de administrador.\n\n\u00bfContinuar?",
    mrc_reiniciar_audio_d:"Reinicia el servicio \u00abAudio de Windows\u00bb (Audiosrv). Requiere administrador.",
    mrc_reiniciar_audio_t:"Reiniciar audio",
    mrc_reiniciar_explorer_c:"Se reiniciar\u00e1 explorer.exe: la barra de tareas y las ventanas del Explorador se cerrar\u00e1n y se volver\u00e1n a abrir.\n\n\u00bfContinuar?",
    mrc_reiniciar_explorer_d:"Recarga la barra de tareas, el Escritorio y el Explorador de archivos (\u00fatil si se congelan).",
    mrc_reiniciar_explorer_t:"Reiniciar Explorer",
    mrc_reparar_sistema_c:"Se ejecutar\u00e1 la reparaci\u00f3n de la imagen de Windows con DISM y un an\u00e1lisis de archivos del sistema con SFC, en segundo plano (puede tardar 20-40 min).\n\nSigue el progreso en la tarjeta \u00abMantenimiento y reparaci\u00f3n de Windows\u00bb.\n\nRequiere privilegios de administrador.\n\n\u00bfContinuar?",
    mrc_reparar_sistema_d:"Ejecuta DISM /RestoreHealth y SFC /scannow en segundo plano (20-40 min). El progreso se sigue en \u00abMantenimiento y reparaci\u00f3n de Windows\u00bb. Requiere administrador.",
    mrc_reparar_sistema_t:"Reparar sistema (DISM + SFC)",
    mrc_sfc_d:"Escanea los archivos protegidos del sistema y repara los que est\u00e9n da\u00f1ados o corruptos.",
    mrc_sfc_t:"Comprobar integridad",
    plan_ahorro:"Ahorro de bater\u00eda",
    plan_alto_rendimiento:"Alto rendimiento",
    plan_equilibrado:"Equilibrado",
    plan_maximo:"M\u00e1ximo rendimiento",
    reccat_desarrollo:"Desarrollo e IA",
    reccat_ia:"IA y Asistentes",
    reccat_juegos:"Juegos y streaming",
    reccat_navegadores:"Navegadores",
    reccat_terminal:"Terminal y l\u00ednea de comandos",
    reccat_terminal_d:"Apps de terminal y l\u00ednea de comandos (CLI): se usan desde una consola (PowerShell, CMD o Windows Terminal), no tienen ventana propia.",
    reccat_utilidades:"Utilidades esenciales",
    srv_audiosrv:"Audio de Windows",
    srv_bthserv:"Soporte Bluetooth",
    srv_desconocido:"Desconocido",
    srv_detenido:"Detenido",
    srv_deteniendo:"Deteniendo",
    srv_dnscache:"Cliente DNS",
    srv_en_ejecucion:"En ejecuci\u00f3n",
    srv_iniciando:"Iniciando",
    srv_nota_dnscache:"Windows protege el reinicio de este servicio",
    srv_pausado:"Pausado",
    srv_spooler:"Cola de impresi\u00f3n",
    srv_wsearch:"Windows Search",
    srv_wuauserv:"Windows Update",
    sub_desarrollo:"Desarrollo",
    sub_gpu:"Shaders GPU",
    sub_navegadores:"Navegadores",
    sub_sistema:"Sistema",
    tweak_busqueda_web_d:"La b\u00fasqueda del men\u00fa Inicio consulta solo el equipo, sin sugerencias web de Bing.",
    tweak_busqueda_web_t:"Desactivar b\u00fasqueda web (Bing) en el men\u00fa Inicio",
    tweak_copilot_d:"Oculta y desactiva Copilot en Windows mediante la directiva TurnOffWindowsCopilot=1.",
    tweak_copilot_t:"Desactivar Copilot",
    tweak_efectos_d:"Desactiva los efectos de transparencia de la interfaz (EnableTransparency=0): Windows responde m\u00e1s r\u00e1pido con menos animaciones.",
    tweak_efectos_t:"Reducir efectos visuales (sin transparency)",
    tweak_hags_d:"Activa la programaci\u00f3n de GPU acelerada por hardware (requiere reiniciar el equipo).",
    tweak_hags_t:"Programaci\u00f3n de GPU acelerada por hardware (HAGS)",
    tweak_menu_contextual_d:"Devuelve el men\u00fa contextual completo cl\u00e1sico (requiere reiniciar el Explorador de Windows).",
    tweak_menu_contextual_t:"Men\u00fa contextual cl\u00e1sico de Windows 11",
    tweak_modo_juego_d:"Activa o desactiva el modo Juego autom\u00e1tico de Windows (GameBar\\AutoGameModeEnabled).",
    tweak_modo_juego_t:"Modo Juego de Windows",
    tweak_recall_d:"Desactiva el an\u00e1lisis de datos de IA de Windows (DisableAIDataAnalysis=1): Recall no captura instant\u00e1neas de pantalla.",
    tweak_recall_t:"Desactivar Recall (an\u00e1lisis de datos de IA)",
    tweak_sin_historial_d:"Desactiva el historial de actividad y la recuperaci\u00f3n de tareas entre dispositivos (EnableActivityFeed=0, directiva de equipo).",
    tweak_sin_historial_t:"Sin historial de actividad ni timeline",
    tweak_sin_publicidad_d:"Desactiva el ID de publicidad de Windows y el contenido sugerido/patrocinado del men\u00fa Inicio (AdvertisingInfo y ContentDeliveryManager).",
    tweak_sin_publicidad_t:"Sin publicidad ni ID de anuncios en Inicio",
    tweak_sugerencias_d:"Elimina \u00abSugerencias\u00bb y contenido patrocinado del men\u00fa Inicio y de Configuraci\u00f3n (ContentDelivery).",
    tweak_sugerencias_t:"Desactivar sugerencias y contenido patrocinado en Inicio",
    tweak_telemetria_d:"Limita los datos de diagn\u00f3stico que Windows env\u00eda a Microsoft al nivel m\u00ednimo (AllowTelemetry=0).",
    tweak_telemetria_t:"Telemetr\u00eda de diagn\u00f3stico m\u00ednima",
    gb_usados:" GB usados",
    componente_s:" componente(s)",
    fecha_desconocida:"fecha desconocida",
    personalizado_ellipsis:"Personalizado\u2026",
    cat_comprimidos_ext:"Comprimidos (.zip/.rar/.7z\u2026)",
    cat_instaladores_ext:"Instaladores (.exe/.msi)",
    analizando:"Analizando\u2026",
    liberados_sep:" liberados, ",
    detalle_log:". Detalle en dstforge_log.txt",
    seleccionado_s:" seleccionado(s) \u00b7 ",
    modelo_s:" modelo(s) \u00b7 ",
    incompleto_s:" incompleto(s) \u00b7 ",
    rondas_lbl:"Rondas:",
    ronda:"ronda",
    sin_mensaje:"sin mensaje",
    reporte_exportado:"Reporte exportado (",
    modo_privacidad_suf:" en modo privacidad.",
    exportar:"Exportar",
    proc_mon_title:"Monitor de procesos y Asistente RAM",
    volver_equilibrado:"Volver a Equilibrado",
    val_activado:"activado",
    val_desactivado:"desactivado",
    val_desconocido:"desconocido",
    smart_temperatura:"Temperatura",
    smart_desgaste:"Desgaste",
    smart_reserva:"Reserva disponible",
    smart_horas:"Horas encendido",
    smart_lecturas:"Lecturas totales",
    smart_ciclos:"Ciclos de encendido",
    smart_errores_rw:"Errores lectura / escritura",
    smart_errores_medios:"Errores de medios",
    smart_temp_aviso:"Tiempo temp. aviso",
    desgaste_2:"Desgaste ",
    act_actualizar_sel:"Actualizar seleccionados",
    instalada_s:" instalada(s)",
    seleccionada_s:" seleccionada(s)",
    drv_inv_err_hw:"\u26a0 Error al consultar el inventario de hardware: ",
    placa_base:"Placa base",
    crear_punto_ahora:"Crear punto ahora",
    bloat_title:"Aplicaciones opcionales de Windows (Bloatware)",
    respaldos_exportados:"Respaldos exportados (",
    exportar_respaldos:"Exportar respaldos (.zip)",
    winsxs_btn:"Limpiar componentes obsoletos",
    winsat_cpu:"Procesador (CPU)",
    instalando_prefix:"Instalando: ",
    inicio_contador_act:"{n} activo(s) \u00b7 ",
    inicio_contador_des:"{n} deshabilitado(s)",
    restaurar_valores_originales:"Restaurar valores originales",
    // v2.1 quick wins (I3/I4): claves nuevas de i18n
    red_banda:"Banda",
    red_canal:"Canal",
    red_dns_personalizado_lbl:"DNS personalizado (IPv4, ej. 94.140.14.14):",
    red_medir_dns:"Medir DNS",
    red_midiendo:"Midiendo\u2026",
    prog_generando:"Generando\u2026",
    prog_activando:"Activando\u2026",
    prog_revirtiendo:"Revirtiendo\u2026",
    procesos_activos_suf:" activos",
    asist_ram_resumen:"Disponible: {disp} \u00b7 Recuperable estimado: {rec} (\u2192 {libres} libres)",
    drv_unidades_pref:"Unidades: ",
    prog_abriendo:"Abriendo\u2026",
    prog_desbloqueando:"Desbloqueando\u2026",
    prog_creando:"Creando\u2026",
    prog_quitando:"Quitando\u2026",
    prog_exportando:"Exportando\u2026",
    prog_respaldando:"Respaldando\u2026",
    ia_respaldar_config_btn:"Respaldar config IA (Strata + OpenCode)",
    config_ia_respaldada:"Config de IA respaldada",
    store_ficha_pref:"Ficha oficial de Microsoft Store: ",
    store_desinstala_pref:"Desinstala ",
    store_consultando_appx:"Consultando Get-AppxPackage\u2026",
    todos_los_discos:"Todos los discos",
    salud_healthy:"Saludable",
    salud_warning:"Advertencia",
    salud_unhealthy:"Crítico",
    // v2.3: configuración y respaldo (export/import .json)
    cfg_title:"Configuración y respaldo",
    cfg_sub:"Exporta e importa en un .json versionado tus preferencias de interfaz, los ajustes de Windows y el historial de escaneos.",
    cfg_exportar_btn:"Exportar configuración (.json)",
    cfg_importar_btn:"Importar configuración (.json)",
    cfg_export_ok:"Configuración exportada ({nombre}).",
    cfg_export_err:"No se pudo exportar la configuración: ",
    cfg_import_invalid:"El archivo no es una configuración DSTForge válida (se requiere schema_version 1): ",
    cfg_import_resumen:"Se importará:",
    cfg_import_ui:"Preferencias de interfaz",
    cfg_import_tw:"{n} ajuste de Windows§1§{n} ajustes de Windows",
    cfg_import_tw_aplicados:"{n} ajuste aplicado§1§{n} ajustes aplicados",
    cfg_import_hist_chk:"Incluir historial de escaneos ({n} registros)",
    cfg_import_aplicar:"Aplicar importación",
    cfg_import_cancel:"Descartar",
    cfg_import_done:"Importación completada. Preferencias de interfaz: {ui} · {tw} · Historial: {hist}.",
    cfg_si:"sí",
    cfg_no:"no",
    cfg_omitidos_admin:"Omitidos por falta de administrador: {lista}. Ejecuta DSTForge como administrador para aplicarlos.",
    cfg_errores:"Errores: ",
    // v2.5: acerca de y actualizaciones (comprobación MANUAL, nunca automática)
    about_title:"Acerca de y actualizaciones",
    about_sub:"Versión instalada de DSTForge y comprobación opcional de releases en GitHub.",
    about_version_lbl:"Versión instalada",
    about_offline_note:"DSTForge es 100% offline por defecto: nunca se conecta a Internet al arrancar ni en segundo plano. Esta comprobación sólo ocurre cuando pulsas «Comprobar actualizaciones».",
    about_check_btn:"Comprobar actualizaciones",
    about_checking:"Comprobando…",
    about_al_dia:"Al día: esta es la última versión publicada.",
    about_nueva:"Nueva versión disponible: {version}",
    about_nueva_publicada:"Publicada el {fecha}",
    about_error:"No se pudo comprobar: ",
    about_respuesta_inesperada:"Respuesta inesperada del servidor",
    about_abrir:"Abrir el Release en el navegador",
    about_abrir_err:"No se pudo abrir el navegador: ",
    // v2.3: perfiles rápidos
    perfiles_title:"Perfiles rápidos",
    perfiles_sub:"Conjuntos de ajustes de 1 clic. Cada cambio respalda su estado original exacto: «Restaurar valores originales» revierte el perfil.",
    perfiles_cargando:"Consultando los perfiles…",
    perfiles_err:"No se pudo leer los perfiles: ",
    perfiles_reversibilidad:"Nota: «Restaurar valores originales» devuelve TODOS los ajustes a su estado exacto anterior (según dstforge_tweaks_backup.json).",
    perfil_gaming:"Gaming",
    perfil_gaming_desc:"Rendimiento: Modo Juego, HAGS, menos efectos visuales y un Inicio sin sugerencias ni publicidad.",
    perfil_privacidad:"Privacidad",
    perfil_privacidad_desc:"Máxima privacidad: telemetría mínima, sin publicidad, sin historial de actividad, sin Copilot ni Recall.",
    perfil_equilibrado:"Equilibrado",
    perfil_equilibrado_desc:"Suave y 100% sin administrador: Modo Juego y un Inicio limpio, sin tocar HAGS ni Copilot.",
    perfil_aplicar:"Aplicar",
    perfil_aplicando:"Aplicando…",
    perfil_requiere_admin:"Requiere administrador",
    perfil_admin_tip:"Algunos ajustes de este perfil escriben directivas en HKLM y requieren ejecutarse como administrador; el resto se aplica igual.",
    perfil_ya_activos:"{n} de {t} ya activos",
    perfil_confirmar:"Se aplicará el perfil «{nombre}» ({n} ajustes). Cada cambio respalda su estado original exacto y «Restaurar valores originales» lo revierte.\n\n¿Continuar?",
    perfil_ok:"Perfil aplicado: {n} ajuste§1§Perfil aplicado: {n} ajustes.",
    perfil_err:"No se pudo aplicar el perfil: ",
  },
  en:{
    // Topbar / scan
    modo_aria:"Interface mode",
    modo_normal:"Normal",
    modo_avanzado:"Advanced",
    modo_normal_tip:"Simplified interface",
    modo_avanzado_tip:"All tools",
    escanear_discos:"Scan all drives",
    escanear_carpeta:"Scan folder",
    escaneando:"Scanning\u2026",
    escaneo_iniciando:"Starting scan...",
    escaneo_en_curso:"Scan in progress\u2026 the summary will appear when it finishes.",
    escaneo_progreso:"Scanning\u2026 {archivos} files \u00b7 {bytes}{actual}",
    ruta_carpeta_placeholder:"Folder path, e.g. C:\\Users\\User\\Downloads",
    admin_badge:"Administrator",
    admin_badge_tip:"DSTForge is running with administrator privileges (elevated token).",
    modo_administrador:"Admin mode",
    modo_administrador_tip:"DSTForge runs without elevation: click to restart as administrator (UAC).",
    // Settings popover
    opciones:"Settings",
    opt_idioma:"Language",
    opt_posicion:"Tab position",
    opt_arriba:"Top",
    opt_izquierda:"Left",
    opt_transparencia:"Transparency (Acrylic)",
    opt_transparencia_nota:"Native Windows Acrylic effect. Turn it off to use the solid theme.",
    opt_auto_escanear:"Scan on startup",
    opt_auto_escanear_rec:"(Recommended)",
    opt_auto_escanear_nota:"Runs \"Scan all drives\" automatically when the app opens.",
    // v2.5: optional system tray mode
    opt_bandeja:"Minimize to tray",
    opt_bandeja_nota:"When you close the window, DSTForge stays open in the tray. Left-click to open it; use \"Exit\" in the menu to close it for real.",
    // Tabs
    tab_resumen:"Summary",
    tab_limpieza:"Cleanup",
    tab_sistema:"System",
    tab_actualizaciones:"Updates",
    tab_apps:"Apps",
    tab_carpetas:"Folders",
    tab_apps_full:"Applications and games",
    tab_carpetas_full:"Folders and files",
    tab_red:"Network",
    tab_ajustes:"Settings",
    // Welcome banner
    banner_vacio:"Click \"Scan all drives\" or scan a folder to get started.",
    banner_titulo:"Welcome to DSTForge.",
    banner_texto:"Everything happens on your machine: no servers and no data sent to the Internet. Scanning is read-only and DSTForge always asks for confirmation before cleaning or changing anything.",
    banner_entendido:"Got it",
    // Summary metric cards
    metric_total:"Total scanned",
    metric_archivos:"Files analyzed",
    metric_tiempo:"Scan time",
    metric_recuperable:"Recoverable space (SAFE)",
    mas:"more",
    menos:"less",
    que_escaneo_anterior:"than in the previous scan.",
    // Scan sections
    espacio_disponible:"Available space",
    // Gaming state
    gaming_estado:"Gaming status",
    gaming_actualizar:"Refresh",
    gaming_consultando:"Checking gaming status\u2026",
    estado_activado:"On",
    estado_desactivado:"Off",
    estado_desconocido:"Unknown",
    estado_habilitado_sin_ejecutar:"Enabled (not running)",
    // Buttons
    soporte_oficial:"Official support",
    utilidad_oficial:"Official utility",
    copiar_modelo:"Copy model",
    reinstalar:"Reinstall",
    reinstalando:"Reinstalling\u2026",
    respaldo_rapido:"Quick backup \"DSTForge\"",
    abrir_carpeta:"Open folder",
    // Badges
    instalada:"Installed",
    no_instalada:"Not installed",
    ya_instalada:"Already installed",
    aplicado:"Applied",
    por_defecto:"Default",
    rec_ya_instalada_titulo:"Already installed (detected on this machine). No need to install it.",
    // Cleanup modal
    modal_titulo:"Empty selected",
    modal_aviso_papelera:"⚠ Emptying the Recycle Bin affects all connected drives.",
    modal_cancelar:"Cancel",
    modal_confirmar:"Empty selected",
    vaciando:"Emptying\u2026",
    // Cache notice
    aviso_cache:"Last scan{extra} — cached data; scan again whenever you like to refresh it.",
    cache_hace_menos_1min:"less than 1 min ago",
    cache_hace:"{n} {u} ago",
    cache_el:"on {fecha}",
    error_desconocido:"unknown error",
    error:"Error: ",
    copiar_salida:"Copy output",
    copiar_ruta:"Copy path",
    mostrar_ruta_completa:"Show full path",
    abrir_ubicacion:"Open location",
    buscar:"Search",
    actualizar:"Refresh",
    act_update_btn:"Update",
    sistema:"System",
    disco:"Disk",
    disco_principal:"Main disk",
    completado:"Completed",
    error_2:"Error",
    sin_fecha:"No date",
    ejecutar:"Run",
    cerrar:"Close",
    cargando:"Loading",
    estado:"Status",
    accion:"Action",
    proceso:"Process",
    puerto:"Port",
    servidor:"Server",
    host:"Host",
    host_2:"Host:",
    media:"Average",
    min:"Min",
    max:"Max",
    min_max:"Min / Max",
    fecha:"Date",
    descripcion:"Description",
    tamano:"Size",
    archivos:"Files",
    seccion:"Section",
    carpeta:"Folder:",
    carpeta_2:"Folder",
    carpetas:"Folders",
    registro:"Registry",
    tarea:"Task",
    todas:"All",
    todos:"All",
    reiniciar:"Restart",
    aplicar:"Apply",
    actual:"Current",
    continuar:"Continue?",
    continuar_2:"\n\nContinue?",
    resultado_s:" result(s)",
    mostrar_mas:"Show more (",
    buscar_duplicados:"Find duplicates",
    seguro:"SAFE",
    cuidado:"CARE",
    simulacion:"Simulation",
    limpieza:"Cleanup",
    equipo:"Machine",
    adaptador:"Adapter",
    senal:"Signal",
    recepcion:"Receive",
    transmision:"Transmit",
    conexion_actual:"Current connection",
    direccion_ip:"IP address",
    mascara_de_subred:"Subnet mask",
    velocidad_del_enlace:"Link speed",
    interfaz:"Interface",
    direccion_local:"Local address",
    remoto:"Remote",
    pid:"PID",
    establecidas:"Established",
    escuchando:"Listening",
    trazando:"Tracing\u2026",
    trazar_ruta:"Trace route",
    latencia_media:"Average latency",
    jitter:"Jitter",
    perdida_de_paquetes:"Packet loss",
    numero_de_pings:"Number of pings",
    mas_rapido:"Fastest",
    vida_util:"Lifespan",
    vida_util_2:"Lifespan ",
    datos_escritos:"Data written",
    tiempo_temp_critica:"Critical temp. time",
    usado:"% used",
    usado_2:"used ",
    asignado_2:"allocated ",
    puntos_disponibles_2:" \u00b7 {n} restore point(s) available",
    en_ruta:" in ",
    lim_papelera_todos:"Recycle Bin (all volumes)",
    lim_temp_usuario:"User temp files",
    lim_temp_sistema:"System temp files",
    lim_cache_wu:"Windows Update cache",
    lim_crashdumps:"Crash dumps (CrashDumps)",
    lim_minidumps:"Memory dumps (Minidump)",
    lim_cache_pip:"pip cache",
    lim_cache_npm_local:"npm cache (Local)",
    lim_cache_npm_roaming:"npm cache (Roaming)",
    lim_cache_pnpm:"pnpm cache",
    lim_cache_uv:"uv cache",
    lim_cache_nuget_v3:"NuGet cache (v3)",
    lim_cache_nuget_clasica:"NuGet cache (classic)",
    lim_cache_yarn:"Yarn cache",
    lim_cache_pyinstaller:"PyInstaller cache",
    lim_cache_gradle:"Gradle cache",
    lim_cache_pat:"{app} cache ({det})",
    app_tipo_juego_steam:"Steam game",
    app_tipo_instalacion:"Installation",
    recapp_python_ultima:"Python (latest version)",
    n:"No.",
    vbs_aislamiento_de_nucleo:"VBS / Core Isolation",
    ahorro_de_energia:"Power saving",
    memoria_ram:"Memory (RAM)",
    graficos_escritorio:"Graphics (Desktop)",
    graficos_3d_juegos:"3D Graphics (Games)",
    tarjeta_grafica:"Graphics card",
    dispositivo:"Device",
    plan_de_energia:"Power plan:",
    hibernacion:"Hibernate: ",
    inicio_rapido:"Fast startup: ",
    proteccion_del_sistema:"System protection: ",
    archivos_detectados:"Files detected: ",
    log_historial_y_respaldos_de_dstforge_se_guardan_e:"DSTForge log, history and backups are stored in:",
    descripcion_opcional:"Description (optional):",
    sin_descripcion:"(no description)",
    juegos:"Games",
    otros:"Other",
    codigo:"Code",
    imagenes:"Images",
    musica:"Music",
    videos:"Videos",
    instaladores:"Installers",
    documentos:"Documents",
    comprimidos:"Compressed",
    temp:"Temp",
    modelos_ia:"AI models",
    bing_weather_clima:"Bing Weather",
    get_started_consejos:"Get Started (tips)",
    people_contactos:"People (Contacts)",
    comparativa_con_el_escaneo_anterior:"Comparison with the previous scan",
    escaneo_completo_del:"Full scan of ",
    la_categoria_que_mas_subio_fue:"The category that rose the most was ",
    la_categoria_que_mas_bajo_fue:"The category that fell the most was ",
    critico:"Critical",
    discos:"Drives",
    uso_actual_de_cada_unidad_fija_escaneo:"Current usage of each fixed drive \u2014 scan: ",
    distribucion_del_almacenamiento_por_tipo_de_cont:"Storage distribution by content type",
    el_historial_aparecera_aqui_tras_el_primer_escan:"The history will appear here after the first full drive scan.",
    evolucion_del_espacio_usado_por_unidad_a_lo_larg:"Used space evolution per drive over time",
    ejecuta_un_segundo_escaneo_para_ver_la_tendencia:"Run a second scan to see the trend.",
    evolucion_del_almacenamiento:"Storage evolution",
    espacio_usado_gb_por_unidad_a_lo_largo_de_los_es:"Used space (GB) per drive across full scans",
    cargando_historial:"Loading history\u2026",
    secciones:"Sections",
    aplicaciones_y_juegos:"Applications and games",
    instalacion_datos_de_usuario_appdata_programdata:"Installation + user data (AppData/ProgramData) grouped by app \u2014 steamapps\\common games are listed separately and not counted inside \"Steam\" \u2014 ",
    buscar_aplicacion_o_juego:"Search app or game...",
    buscar_restos:"Find leftovers",
    busca_las_carpetas_que_esta_app_deja_atras_en_ap:"Finds the folders this app leaves behind in AppData/ProgramData (strict matching threshold).",
    restos_carpetas_residuales_en_appdata_programdat:"Leftovers: residual folders in AppData/ProgramData after uninstalling.",
    carpetas_mas_pesadas:"Heaviest folders",
    tamano_recursivo_real_incluye_subcarpetas:"Real recursive size (includes subfolders) \u2014 ",
    buscar_carpeta:"Search folder...",
    carpeta_recursiva:"Folder (recursive)",
    archivos_grandes:"Large files",
    mas_de_200_mb_cada_uno:"Over 200 MB each \u2014 ",
    buscar_archivo:"Search file...",
    archivos_pesados:"Heavy files",
    localiza_archivos_grandes_olvidados_por_tamano_m:"Locates forgotten large files by minimum size and category \u2014 read-only search (deletes nothing)",
    ruta_de_la_carpeta_a_buscar:"Folder path to search\u2026",
    minimo:"Minimum:",
    tamano_minimo_en_mb:"Minimum size in MB",
    categoria:"Category:",
    indica_un_tamano_minimo_personalizado_valido_mb:"Enter a valid custom minimum size (MB).",
    falta_la_carpeta_a_buscar:"The folder to search is missing.",
    elige_una_carpeta_un_tamano_minimo_y_una_categor:"Choose a folder, a minimum size and a category, then click \"Search\".",
    archivos_analizados:" files analyzed \u00b7 ",
    archivo_s:" file(s) \u2265 ",
    no_se_encontraron_archivos_con_esos_filtros_en:"No files found with those filters in ",
    analisis_en:" \u00b7 analysis in ",
    mas_pesados_de:" heaviest of ",
    se_muestran_los:"Showing the ",
    buscar_duplicados_en_carpeta:"Find duplicates in folder",
    deteccion_en_3_fases_tamano_exacto_hash_parcial:"3-phase detection (exact size \u2192 partial 64 KB hash \u2192 full SHA-256) \u2014 safe selection per group: at least one copy is always kept",
    se_bloquean_las_rutas_criticas_del_sistema_windo:"Critical system paths are blocked (Windows, Program Files, ProgramData). Files go to the Recycle Bin: they are never deleted permanently and everything stays recoverable.",
    falta_la_carpeta_a_analizar:"\u26a0 The folder to analyze is missing.",
    elige_una_carpeta_por_defecto_descargas_y_pulsa:"Choose a folder (Downloads by default) and click \"Find duplicates\".",
    archivos_2:" files \u00b7 ",
    no_se_encontraron_duplicados_en:"No duplicates found in ",
    archivos_analizados_2:" files analyzed",
    carpeta_3:" \u00b7 folder ",
    archivos_identicos:" identical files \u00b7 ",
    cada_uno:" each",
    conserva_al_menos_una_copia:"Keeps at least one copy",
    para_enviar_copias_debes_dejar_siempre_al_menos:"To send copies you must always leave at least one in its original folder.",
    grupos_con_mayor_espacio_recuperable:" groups with the most recoverable space.",
    archivo_s_a_la_papelera_de_reciclaje_quedan_recu:" file to the Recycle Bin (it stays recoverable; it is not deleted permanently).\n\nAt least \u00a71\u00a7 files to the Recycle Bin (they stay recoverable; they are not deleted permanently).\n\nAt least ",
    copia_s_en_su_carpeta_original_continuar:" copy will be kept in its original folder.\n\nContinue?\u00a71\u00a7 copies will be kept in their original folder.\n\nContinue?",
    archivo_s_enviados_a_la_papelera:" file(s) sent to the Recycle Bin (",
    recuperables_vuelve_a_buscar_para_actualizar_los:") \u2014 recoverable. Search again to refresh the groups.",
    restos_de:"Leftovers of \"",
    carpetas_que_coinciden_con_esta_aplicacion_en_ap:"Folders matching this application in %APPDATA%, %LOCALAPPDATA% and %PROGRAMDATA% (strict threshold) \u2014 check the ones you want to send to the Recycle Bin",
    buscando_restos:"Searching leftovers\u2026",
    no_se_encontraron_carpetas_de_restos_para_esta_a:"No leftover folders found for this application.",
    carpeta_s:" folder(s) \u00b7 ",
    archivo_s_2:" file(s)",
    enviar_a_la_papelera:"Send to recycle bin",
    carpeta_s_de_restos_a_la_papelera_de_reciclaje_q:" leftover folder to the Recycle Bin (it stays recoverable).\n\nContinue?\u00a71\u00a7 leftover folders to the Recycle Bin (they stay recoverable).\n\nContinue?",
    se_enviaran:"About to send ",
    elemento_s_enviados_a_la_papelera:" element(s) sent to the Recycle Bin (",
    no_hay_elementos_seleccionables_para_limpiar:"There are no selectable elements to clean.",
    a_la_papelera:" to the recycle bin",
    enviar_a_papelera:"Send to Recycle Bin",
    enviar:"Send ",
    enviado_a_la_papelera:"Sent to the Recycle Bin: ",
    archivo_s_recuperables:" file(s) (recoverable).",
    error_al_enviar_a_la_papelera:"Error sending to the Recycle Bin: ",
    volver_a_buscar:"Search again",
    archivos_borrados:" files deleted",
    omitidos_por_permisos:" skipped due to permissions",
    omitidos_por_estar_en_uso:" skipped because in use",
    nada_que_limpiar_de_momento_o_todo_ya_ha_sido_li:"Nothing to clean right now \u2014 or everything has already been cleaned in this session.",
    recomendaciones:"Recommendations",
    vaciar_seleccionados:"Empty selected (",
    vaciar_seleccionados_2:"Empty selected",
    se_vaciaran:"About to empty ",
    elemento_s_por_un_total_estimado_de:" element(s) for an estimated total of ",
    que_puedes_vaciar_con_seguridad_y_que_conviene_r:"What you can safely empty and what is worth reviewing \u2014 system and current-user caches (independent of the scanned folder)",
    vaciar_con_casillas_de_verificacion:"Empty with checkboxes",
    seleccionar_todo:" Select all",
    papelera_del_sistema:"System Recycle Bin",
    se_necesita_ejecutar_la_app_como_administrador_p:"The app must run as Administrator to empty this folder.",
    requiere_administrador:"Requires administrator",
    requiere_administrador_para_vaciarse:"Requires Administrator to empty.",
    limpiar_este:"Clean this",
    limpiando:"Cleaning\u2026",
    solo_informativa_no_se_borra_directamente_con_se:"Informational only \u2014 not deleted directly by \u201cSelect all\u201d: review each element and decide manually",
    sistema_no_borrar:"System / Do not delete",
    archivo_critico_de_windows_pagefile_hiberfil_swa:"Critical Windows file (pagefile/hiberfil/swapfile): it must not be deleted.",
    archivo_critico_de_windows_solo_informativo_no_s:"Critical Windows file: informational only, not deleted.",
    se_borra_el_archivo_suelto:"The loose file is deleted.",
    se_vacia_el_contenido_de_la_carpeta:"The folder content is emptied.",
    k:"\u26a0 ",
    en_ejecucion_cierralo_antes_de_limpiar:" running \u2014 close it before cleaning",
    la_app_debe_cerrarse_antes_de_limpiar_su_cache_s:"The app must be closed before cleaning its cache (its files are in use).",
    error_al_limpiar:"Error cleaning: ",
    auditor_de_modelos_ia_gguf_safetensors:"AI models auditor (.gguf / .safetensors)",
    analizar_modelos:"Analyze models",
    volver_a_analizar:"Analyze again",
    error_al_analizar_los_modelos:"Error analyzing the models: ",
    aun_no_hay_analisis_pulsa_analizar_modelos_para:"No analysis yet. Click \"Analyze models\" to look for incomplete downloads, orphan shards and multiple quantizations in your AI model paths.",
    shard_s_huerfano_s:" orphan shard(s) \u00b7 ",
    grupo_s_con_cuantizaciones_multiples:" group(s) with multiple quantizations",
    sin_hallazgos_no_se_detectaron_descargas_incompl:"No findings: no incomplete downloads, orphan shards or multiple quantizations were detected.",
    shards_huerfanos:"Orphan shards",
    faltan_las_partes:" \u2014 missing parts ",
    cuantizaciones_multiples_del_mismo_modelo:"Multiple quantizations of the same model",
    archivo_s_a_la_papelera_de_reciclaje_quedaran_re:" file to the Recycle Bin?\nIt will stay recoverable (not deleted permanently).\u00a71\u00a7 files to the Recycle Bin?\nThey will stay recoverable (not deleted permanently).",
    exe_msi_con_mas_de_30_dias_solo_informativo_envi:".exe / .msi older than 30 days \u2014 informational only; sending to the Recycle Bin is recoverable",
    instaladores_olvidados_en_descargas:"Forgotten installers in Downloads",
    buscar_instaladores_antiguos:"Find old installers",
    archivos_punto:" file(s) \u00b7 ",
    error_al_buscar_instaladores:"Error searching installers: ",
    aun_no_hay_busqueda_pulsa_buscar_instaladores_an:"No search yet. Click \"Find old installers\" to locate .exe/.msi older than 30 days in Downloads.",
    sin_hallazgos_no_hay_instaladores_antiguos_en_de:"No findings: no old installers in Downloads.",
    dias:" days",
    instalador_es_antiguo_s_a_la_papelera_de_recicla:" old installer to the Recycle Bin?\nIt will stay recoverable (not deleted permanently).\u00a71\u00a7 old installers to the Recycle Bin?\nThey will stay recoverable (not deleted permanently).",
    senal_wi_fi:"Wi\u2011Fi signal",
    adaptador_inalambrico_activo_netsh_wlan_show_int:"Active wireless adapter (netsh wlan show interfaces)",
    consultando_el_adaptador_activo:"Querying the active adapter\u2026",
    sin_datos_del_adaptador:"No adapter data.",
    no_se_pudo_leer_la_configuracion:"Could not read the configuration: ",
    origen_dns:"DNS origin",
    servidores_dns:"DNS servers",
    sin_privilegios_de_administrador_las_acciones_qu:"Without administrator privileges: actions that change the configuration may fail.",
    error_en_el_benchmark:"Error in the benchmark: ",
    benchmark_de_dns:"DNS benchmark",
    consulta_dns_real_udp_al_puerto_53_de_www_google:"Real DNS query (UDP to port 53) of www.google.com against several servers \u2014 without the system local cache",
    servidor_con_menor_latencia_media_en_este_benchm:"Server with the lowest average latency in this benchmark.",
    coincide_con_el_servidor_dns_configurado_ahora_e:"Matches the DNS server currently configured on the adapter.",
    dns_secundario_que_se_aplicara_con_aplicar:"Secondary DNS that will be applied with \"Apply\".",
    alternativo_al_adaptador_activo:" (alternate) to the active adapter.",
    se_aplicara_el_dns:"The DNS ",
    al_adaptador_activo_la_configuracion_de_red_camb:") to the active adapter. The network configuration will change instantly.\n\nContinue?",
    dns_mas_rapido:"Fastest DNS: ",
    con:") with ",
    ms_de_media_en:" ms average on ",
    restaurar_dns_automatico_dhcp:"Restore automatic DNS (DHCP)",
    no_se_pudieron_leer_las_conexiones:"Could not read the connections.",
    error_al_consultar_los_puertos:"Error querying the ports: ",
    puertos_tcp_y_conexiones_por_proceso:"TCP ports and connections per process",
    puertos_en_escucha_y_conexiones_activas_con_el_p:"Listening ports and active connections with the owning process (Get-NetTCPConnection)",
    buscar_puerto_proceso_o_pid:"Search port, process or PID\u2026",
    no_se_pudo_obtener_la_ip_publica:"Could not get the public IP.",
    sin_conexion_o_el_servicio_no_respondio:"No connection or the service did not respond: ",
    escribe_un_host_o_una_ip_para_trazar_la_ruta:"Type a host or an IP to trace the route.",
    la_traza_no_pudo_completarse:"The trace could not complete.",
    ip_publica_y_traza_rapida_tracert:"Public IP and quick trace (tracert)",
    comprueba_tu_conexion_a_internet_y_la_ruta_hasta:"Check your internet connection and the route to a host (short 12-hop tracert)",
    consultar_ip_publica:"Check public IP",
    consultando:"Querying\u2026",
    ip_publica_detectada:"Detected public IP:",
    k_1_1_1_1_o_cloudflare_com:"1.1.1.1 or cloudflare.com",
    trazando_la_ruta_hasta_12_saltos_puede_tardar_un:"Tracing the route (up to 12 hops, may take a few seconds)\u2026",
    limpieza_rapida_de_red:"Quick network cleanup",
    acciones_de_diagnostico_y_restablecimiento_requi:"Diagnostic and reset actions (require administrator)",
    limpiar_cache_dns:"Clear DNS cache",
    renovar_ip:"Renew IP",
    ipconfig_release_y_renew:"ipconfig /release and /renew",
    la_conexion_se_cortara_temporalmente_durante_uno:"\u26a0 The connection will drop temporarily for a few seconds while the IP is released and renewed. Programs with an active connection may lose it momentarily.",
    restablecer_winsock:"Reset Winsock",
    netsh_winsock_reset_pide_reiniciar:"netsh winsock reset (asks to restart)",
    se_restablece_el_catalogo_winsock_completo_requi:"\u26a0 The full Winsock catalog is reset: it requires RESTARTING WINDOWS to apply the changes. Close programs that use network connections first.",
    reinicia_el_equipo_para_aplicar_los_cambios:" Restart the machine to apply the changes.",
    prueba_de_estabilidad:"Stability test",
    latencia_jitter_y_perdida_de_paquetes_contra_un:"Latency, jitter and packet loss against a host",
    muestras:"Samples",
    errores:"Errors",
    acciones_rapidas_de_rescate:"Quick rescue actions",
    recuperaciones_rapidas_para_fallos_comunes_cada:"Quick recoveries for common failures: each action asks for confirmation before running.",
    programacion_de_gpu_por_hardware_hwschmode_2:" \u00b7 Hardware-accelerated GPU scheduling (HwSchMode=2)",
    proteccion_basada_en_virtualizacion_lista_pero_i:" \u00b7 Virtualization-based protection ready but inactive",
    modo_juego:"Game Mode",
    hags:"HAGS",
    vbs:"VBS",
    reporte_de_diagnostico_exportable:"Exportable diagnostic report",
    genera_un_resumen_completo_hardware_s_m_a_r_t_nv:"Generates a complete summary (hardware, NVMe S.M.A.R.T., drivers, critical events and network) in dark HTML 100% offline, JSON or ZIP package.",
    nota_breve_del_problema_opcional:"Brief note about the problem (optional)",
    modo_privacidad_ocultar_usuario_equipo_ip_public:"Privacy mode: hide user, machine, public IP and local IP",
    no_se_pudo_generar_el_reporte_http:"Could not generate the report (HTTP ",
    se_cerrara_forzosamente:"It will be force-closed \"",
    guarda_cualquier_trabajo_sin_guardar_antes_de_co:"\". Save any unsaved work before continuing.\n\nEnd it now?",
    proceso_finalizado:"Process ended.",
    modo_juego_ia_activado_plan_alto_rendimiento_app:"\u26a1 Game Mode / AI on (High performance plan). Closable apps highlighted.",
    plan_equilibrado_restaurado_modo_juego_ia_desact:"\u2713 Balanced plan restored: Game Mode / AI off.",
    no_se_pudo_cambiar_el_plan_de_energia:"Could not change the power plan.",
    agrupar_por_app:"Group by app",
    auto_actualizar_3s:"Auto-refresh (3s)",
    preparar_ram_para_ia_juego:"Prepare RAM for AI / Gaming",
    modo_juego_ia_activo:"Game Mode / AI on \u2713",
    activar_modo_juego_ia:"Turn on Game Mode / AI",
    modo_juego_ia_activo_alto_rendimiento_las_apps_c:"\u26a1 Game Mode / AI on (High performance): closable apps are highlighted below.",
    no_se_detectaron_aplicaciones_pesadas_en_segundo:"No heavy background applications from the safe catalog were detected.",
    pulsa_actualizar_para_inspeccionar_el_uso_de_ram:"Click \"Refresh\" to inspect RAM and CPU usage in real time.",
    no_se_pudieron_leer_los_procesos:"Could not read the processes: ",
    sin_procesos_para_mostrar:"No processes to show.",
    instancias:"Instances",
    proceso_critico_del_sistema_o_de_dstforge_no_se_pe:"Critical system or DSTForge process: ending it is not allowed.",
    se_reiniciara_el_servicio:"The service \" ",
    requiere_privilegios_de_administrador_reiniciar:"). Requires administrator privileges.\n\nRestart service?",
    servicio_reiniciado:"Service restarted.",
    estado_en_vivo_y_reinicio_rapido_del_catalogo_se:"Live status and quick restart of the safe catalog of system services (without opening services.msc).",
    sin_privilegios_de_administrador_puedes_consulta:"\u26a0 Without administrator privileges: you can check the status, but restarting services requires running DSTForge as administrator.",
    pulsa_actualizar_para_consultar_el_estado_de_los:"Click \"Refresh\" to query the status of the key services.",
    no_se_pudieron_consultar_los_servicios:"Could not query the services: ",
    sin_datos_de_servicios_clave:"No key services data.",
    en_ejecucion:"Running",
    inicio:"Startup: ",
    servicio_del_sistema_windows:"Windows system service",
    windows_protege_el_reinicio_directo_de_este_serv:"Windows protects the direct restart of this service.",
    requiere_ejecutar_dstforge_como_administrador:"Requires running DSTForge as administrator.",
    reiniciar_dstforge_como_administrador_se_abrira_el:"Restart DSTForge as administrator? The Windows User Account Control (UAC) prompt will open.",
    entrada_de_las_claves_run_del_registro_hkcu_hklm:"Entry in the Registry Run keys (HKCU / HKLM / WOW6432Node)",
    archivo_o_acceso_directo_en_la_carpeta_de_inicio:"File or shortcut in the Startup folder (user or \"All users\")",
    tarea_del_programador_de_tareas_con_disparador_a:"Task Scheduler task with the \"At log on\" trigger",
    ningun_resultado_para_ese_filtro:"No result for that filter.",
    no_hay_entradas_de_inicio_automaticas:"There are no automatic startup entries.",
    sin_datos_del_gestor_de_inicio:"No startup manager data.",
    no_se_pudo_leer_el_inicio_automatico:"Could not read the automatic startup: ",
    es_una_tarea_del_programador_de_tareas_con_dispa:"\" is a Task Scheduler task with the \"At log on\" trigger: disabling it will prevent it from running at log on.\n\n",
    la_accion_es_reversible_dstforge_registra_el_cambi:"The action is REVERSIBLE: DSTForge records the change in dstforge_startup_backup.json and you can re-enable it with \"Enable\".\n\n",
    es_una_entrada_del_ambito_sistema_hklm_afecta_al:"\" is a System-scope entry (HKLM): it affects the startup of all users of the machine.\n\n",
    dstforge_guarda_un_respaldo_exacto_en_dstforge_start:"DSTForge keeps an exact backup in dstforge_startup_backup.json, so you can revert it later with \"Enable\".\n\n",
    deshabilitar_de_todos_modos:"Disable anyway?",
    deshabilitando:"Disabling\u2026",
    habilitando:"Enabling\u2026",
    quote_open:"\"",
    quote_close:"\"",
    sin_buscar_todavia:"not searched yet",
    todo_actualizado:"everything up to date",
    el_id_viene_truncado_en_la_tabla_de_winget_no_se:"The ID is truncated in the winget table (\u2026): it cannot be used to update. Click \"Check for updates\" to get the full ID.",
    ya_hay_una_cola_de_actualizacion_en_ejecucion:"There is already an update queue running",
    seleccionar_para_actualizar:"Select to update",
    actualizar_quote:"Update \"",
    a_la_version:"\" to version ",
    winget_missing:"winget is not available on this machine.",
    buscar_actualizaciones:"Check for updates",
    buscando:"Searching\u2026",
    actualizar_seleccionados:"Update selected (",
    actualizar_seleccionados_2:"Update selected",
    progreso_de_instalacion:"Installation progress",
    cola_detenida_tras_el_paquete_en_curso:" \u00b7 queue stopped after the current package",
    con_error:" with errors",
    punto_duracion:" \u00b7 duration ",
    el_paquete_esta_instalado_en_el_ambito_de_usuari:"The package is installed in the user scope and could not be updated from administrator mode.",
    error_en_la_cola:"\u26a0 Error in the queue: ",
    version_no_determinada:"\u26a0 Winget could not determine the installed version (common with Roblox). Try updating from the Microsoft Store or reinstalling the app.",
    copiar_comando:"Copy command",
    microsoft_store_no_respondio_a_tiempo_listado:"\u2139 Microsoft Store did not respond in time: listing ",
    obtenido_solo_de_la_fuente_winget:"obtained only from the \"winget\" source",
    winget_no_disponible_en_este_equipo:"winget not available on this machine.",
    winget_fallo:"winget failed.",
    timeout_al_consultar_winget_la_respuesta_tardo:"\u26a0 Timeout querying winget: the response took ",
    mas_de:"more than ",
    s_intentalo_de_nuevo:" s. Try again.",
    error_al_consultar_winget:"\u26a0 Error querying winget: ",
    error_al_iniciar_la_actualizacion:"\u26a0 Error starting the update: ",
    error_al_detener_la_cola:"\u26a0 Error stopping the queue: ",
    consultando_catalogo:"querying catalog\u2026",
    catalogo_no_cargado:"catalog not loaded",
    juegos_y_streaming:"Games & streaming",
    ya_hay_una_cola_en_ejecucion:"There is already a queue running",
    ultima_version_oficial:"\" (latest official version).",
    instalar_quote:"Install \"",
    cola_detenida_tras_la_app_en_curso:" \u00b7 queue stopped after the current app",
    app_s_instaladas:" app(s) installed",
    error_en_la_instalacion:"\u26a0 Error in the installation: ",
    tu_carpeta_de_descargas:"your Downloads folder",
    no_se_pudo_abrir_la_carpeta:"\u26a0 Could not open the folder: ",
    se_instalaran:"About to install ",
    app_s_con_winget_ultima_version_oficial_en_silen:" app(s) with winget (latest official version, silently):\n\n",
    simulacion_dry_run_no_se_instalo_nada:"Simulation (DRY_RUN): nothing was installed.",
    error_al_iniciar_la_instalacion:"\u26a0 Error starting the installation: ",
    con_driver_antiguo_18_meses:" with outdated driver (>18 months)",
    componente_s_inventariado_s:" component(s) inventoried",
    energia_arranque:"Power and startup",
    consultando_los_planes_de_energia:"Querying the power plans\u2026",
    no_se_pudo_leer_la_configuracion_de_energia:"\u26a0 Could not read the power configuration: ",
    desbloquear_maximo_rendimiento:"Unlock Ultimate Performance",
    anade_el_plan_oculto_maximo_rendimiento_ultimate:"Adds the machine's hidden \"Ultimate Performance\" plan.",
    maximo_rendimiento_disponible:"Ultimate Performance available",
    el_plan_maximo_rendimiento_ultimate_performance:"The \"Ultimate Performance\" plan is already available on this machine.",
    no_se_pudieron_listar_los_planes:"Could not list the plans: ",
    desactivar_hibernacion:"Disable hibernate",
    habilitar_hibernacion:"Enable hibernate",
    desactivar_inicio_rapido:"Disable fast startup",
    activar_inicio_rapido:"Turn on fast startup",
    sin_privilegios_de_administrador_los_cambios_de:"\u26a0 Without administrator privileges: power and fast startup changes may fail.",
    se_volvera_a_crear:" (it will be created again).",
    se_liberara_al_desactivarla:" (it will be freed when disabled).",
    se_habilitara_la_hibernacion_powercfg_h_on:"Hibernate will be enabled (powercfg /h on).",
    se_desactivara_la_hibernacion_y_se_eliminara_c_h:"Hibernate will be disabled and C:\\hiberfil.sys will be deleted.",
    crea_y_consulta_los_puntos_de_restauracion_de_wi:"Create and view Windows restore points (System Protection).",
    creando_punto_de_restauracion:"Creating restore point\u2026",
    p_ej_antes_de_actualizar_drivers:"e.g. \"Before updating drivers\"",
    crea_en_un_clic_el_punto_dstforge_respaldo_tipo_mo:"Creates the \"DSTForge Respaldo\" point (MODIFY_SETTINGS type) in one click before touching deep settings. Requires administrator.",
    consultando_los_puntos_de_restauracion:"Querying the restore points\u2026",
    no_se_pudieron_leer_los_puntos:"\u26a0 Could not read the points: ",
    sin_datos_de_espacio_ejecuta_dstforge_como_adminis:"no space data (run DSTForge as administrator to see them)",
    proteccion_sin_espacio_asignado:"System protection disabled or no copy space assigned",
    no_hay_puntos_de_restauracion_disponibles:"There are no restore points available.",
    error_al_sondear_la_creacion_del_punto:"\u26a0 Error polling the point creation: ",
    se_creara_el_punto_de_restauracion_dstforge_respal:"The \"DSTForge Respaldo\" restore point (MODIFY_SETTINGS type) will be created.\n\nContinue?",
    respaldo_rapido_dstforge:"Quick backup \"DSTForge\"",
    devuelve_todos_los_ajustes_al_estado_exacto_ante:"Returns all tweaks to their exact previous state (per dstforge_tweaks_backup.json).",
    cambios_practicos_y_reversibles_cada_ajuste_resp:"Practical and reversible changes: each tweak backs up its exact original state in dstforge_tweaks_backup.json before the first change.",
    consultando_el_estado_de_los_ajustes:"Querying the tweaks status\u2026",
    no_se_pudo_leer_el_estado_de_los_ajustes:"\u26a0 Could not read the tweaks status: ",
    requiere_reiniciar_el_sistema:"Requires system restart",
    el_surte_efecto_tras_reiniciar_el_equipo:"It takes effect after restarting the machine.",
    requiere_reiniciar_explorer:"Requires Explorer restart",
    reinicia_explorer_exe_para_que_surta_efecto:"Restarts explorer.exe so it takes effect.",
    escribir_esta_directiva_requiere_privilegios_de:"Writing this policy requires administrator privileges.",
    estado_original_respaldado_en_dstforge_tweaks_back:"Original state backed up in dstforge_tweaks_backup.json",
    reiniciar_explorer_ahora:"Restart Explorer now",
    reinicia_explorer_exe_ya_para_que_el_menu_contex:"Restarts explorer.exe now so the classic context menu takes effect.",
    sin_privilegios_de_administrador_algunas_directi:"\u26a0 Without administrator privileges: some policies (e.g. telemetry or HAGS in HKLM) may fail to write.",
    peticion_rechazada_por_seguridad_origen_contenid:"\": request rejected for security (origin/content not allowed); it is not a permissions problem.",
    sesion_caducada_recarga_la_pagina_e_intentalo_de:"\": session expired; reload the page and try again.",
    se_restauraran_los_valores_originales_de_todos_l:"The ORIGINAL values of all modified tweaks will be restored (per dstforge_tweaks_backup.json): values or keys that did not exist before will be removed.\n\nContinue?",
    desactivar:"Disable",
    activar:"Enable",
    comprobando:"Checking\u2026",
    comprobar_instaladas:"Check installed",
    solo_apps_opcionales_de_un_catalogo_cerrado_copi:"Only optional apps from a closed catalog (Copilot, Bing News, Solitaire\u2026). Nothing critical from the system is ever included (Edge WebView2, Microsoft Store, Windows Security, Calculator). Every app can be reinstalled at any time from the Microsoft Store.",
    abrir_ficha_oficial:"Open official page",
    pulsa_comprobar_instaladas_para_ver_que_apps_del:"Click \"Check installed\" to see which catalog apps are on this machine.",
    no_se_pudo_comprobar_las_apps_instaladas:"\u26a0 Could not check the installed apps: ",
    version:" \u00b7 version ",
    desinstalar_quote:"It will be uninstalled \"",
    puedes_reinstalarla_en_cualquier_momento_con_rei:"You can reinstall it at any time with \"Reinstall\" or from the Microsoft Store.\n\n",
    reinstalar_quote:"It will be reinstalled \"",
    ejecucion_silenciosa_winget_registro_appx_ficha:"\" (silent run: winget \u2192 AppX registration \u2192 Store page).\n\nIt may take a few minutes.\n\nContinue?",
    datos_respaldos:"Data and backups",
    consultando_la_carpeta_de_datos:"Querying the data folder\u2026",
    no_se_pudo_leer_la_carpeta_de_datos:"\u26a0 Could not read the data folder: ",
    modo_portable_los_datos_viven_junto_al_ejecutabl:"Portable mode: the data lives next to the executable (portable.flag or legacy data).",
    modo_appdata_los_datos_viven_en_localappdata_sys:"AppData mode: the data lives in %LOCALAPPDATA%\\DSTForge.",
    abrir_carpeta_de_datos:"Open data folder",
    zip_ligero_con_las_configs_json_md_de_opencode_y:"Light ZIP with the OpenCode and Strata JSON/MD configs ",
    nunca_modelos_gguf_readme_con_los_comandos_para:"(never .gguf models) + README with the commands to reinstall after ",
    ocultar_registro_de_cambios:"Hide change log",
    ver_registro_de_cambios:"View change log",
    deshacer_todo_lo_que_toco_dstforge:"Undo everything DSTForge touched",
    deshaciendo:"Undoing\u2026",
    carpeta_de_datos_abierta_en_el_explorador:"\u2713 Data folder opened in Explorer.",
    no_se_pudieron_exportar_los_respaldos_http:"Could not export the backups (HTTP ",
    no_se_pudo_respaldar_la_config_de_ia_http:"Could not back up the AI config (HTTP ",
    error_del_servidor:"server error",
    log_titulo:"Change log (latest DSTForge actions)",
    cargando_registro:"Loading log\u2026",
    no_se_pudo_leer_el_registro:"\u26a0 Could not read the log: ",
    todavia_no_hay_registro_de_cambios_dstforge_aun_no:"There is no change log yet: DSTForge has not run any action that gets logged.",
    abrir_carpeta_en_appdata:"Open folder in AppData",
    copiar_registro:"Copy log",
    copiado:"Copied",
    error_al_copiar_el_registro:"Could not copy the log",
    registro_vacio:"(empty log)",
    se_restauraran_los_valores_originales_de_todos_l_2:"The ORIGINAL values of all tweaks modified by DSTForge will be restored and the startup entries DSTForge disabled will be re-enabled (per its JSON backups).\n\nContinue?",
    error_al_escanear:"Scan error",
    escribe_una_ruta_de_carpeta_primero:"Type a folder path first.",
    ruta_no_indicada:"No path given",
    servicios_clave_de_windows:"Key Windows services",
    act_no_runs_note:"No update runs yet: check programs and click \u201cUpdate selected\u201d, or use the \u201cUpdate\u201d button of each row.",
    act_stopping_app:"Stopping after the current app\u2026",
    diag_title:"System quick status",
    gaming_btn:"Refresh",
    diag_loading:"Querying the system status\u2026",
    diag_err:"Could not read the system status: ",
    diag_ram:"RAM memory",
    bateria:"Battery",
    ev_title:"Critical error viewer (BSOD / TDR / Kernel-Power)",
    ev_sub:"Latest 41 / 1001 / 4101 / 6008 events from the System and Application logs.",
    ev_loading:"Querying the event viewer\u2026",
    ev_err:"Could not query the event viewer: ",
    ev_empty:"No recent critical errors",
    gaming_sub:"Machine gaming configuration (read-only): Game Mode, HAGS and VBS / Core Isolation. To change them use \"Windows 11 Settings\".",
    gaming_err:"\u26a0 Could not read the gaming status: ",
    admin_perm_title:"Administrator permissions",
    reiniciar_admin_btn:"Restart as administrator",
    admin_std_note:"DSTForge is running in standard mode. Restarting as administrator will open the Windows User Account Control (UAC) prompt; you can keep using it without elevation.",
    ambito_sistema_tip:"HKLM Registry entry: affects all users of the machine.",
    ambito_sistema:"System",
    ambito_usuario_tip:"HKCU Registry entry: only affects the current user.",
    ambito_usuario:"User",
    inicio_title:"Programs at Windows startup",
    inicio_buscar_ph:"Search by name or command\u2026",
    inicio_admin_note:"\u26a0 Without administrator privileges: entries in the \"System\" scope (HKLM Registry keys, all-users Startup folders and Task Scheduler tasks) may require administrator to disable or enable.",
    programa_th:"Program",
    ambito_th:"Scope",
    origen_th:"Origin",
    comando_th:"Command",
    estado_th:"Status",
    accion_th:"Action",
    inicio_loading:"Querying the startup entries\u2026",
    // v2.4: Task Scheduler manager card (Sistema tab).
    tareas_title:"Task Scheduler",
    tareas_buscar_ph:"Search by name or author\u2026",
    tareas_solo_activas:"Active only",
    tareas_todas:"All",
    tareas_mostrar_windows:"Show Windows tasks (read-only)",
    tareas_actualizar:"Refresh",
    tareas_loading:"Querying the scheduled tasks\u2026",
    tareas_no_data:"No data: click \"Refresh\".",
    tareas_empty:"No scheduled tasks match this filter.",
    tareas_err:"Could not list the scheduled tasks: ",
    tareas_nombre_th:"Name",
    tareas_ruta_th:"Path",
    tareas_autor_th:"Author",
    tareas_ultima_ejec_th:"Last run",
    tareas_resultado_th:"Result",
    tareas_habilitar:"Enable",
    tareas_deshabilitar:"Disable",
    tareas_solo_lectura:"Read-only",
    tareas_estado_ready:"Ready",
    tareas_estado_running:"Running",
    tareas_estado_disabled:"Disabled",
    tareas_sistema_tip:"Windows core task: read-only.",
    tareas_admin_tip:"This task usually requires administrator mode.",
    tareas_resultado_ok_tip:"Last run succeeded (code 0).",
    tareas_admin_note:"\u26a0 Without administrator privileges: enabling or disabling some tasks may require elevating DSTForge to administrator mode.",
    tareas_confirm_des:"Disable task \"{n}\" in {r}?\nThe previous state is saved in {f} and the change is 100% reversible.",
    tareas_contador:"task(s)",
    tareas_resultado_ejec_tip:"the task is currently running",
    tareas_resultado_pendiente_tip:"the task has not run yet",
    discos_crit_alert:"\u26a0 Critical NVMe alert (0x",
    discos_crit_tail:"): check the status and back up your data.</div>",
    discos_smart_src_tip:"Source of the SMART metrics",
    discos_operativo:"Operational: ",
    discos_smart_nodata:"\u2139 No SMART metrics: reading drive sensors requires running DSTForge as administrator.",
    discos_title:"Physical drives health",
    discos_loading:"Querying the physical drives health\u2026",
    discos_no_data:"No data: click \"Refresh\".",
    discos_err:"Could not read the drives health: ",
    discos_none:"No physical drives were returned.",
    mant_title:"Windows maintenance and repair (SFC / DISM)",
    winsxs_admin_note:"\u26a0 SFC and DISM require administrator privileges: run DSTForge as administrator to launch these tasks.",
    run_btn:"Run",
    running_prefix:"Running: ",
    task_label:"Task \"",
    task_done_code:"\" finished \u2014 code ",
    mant_no_data:"No maintenance data yet.",
    copy_out_btn:"Copy output",
    winsat_title:"Windows performance assessment \u2014 WinSAT",
    winsat_desc:"Scores saved by the last full Windows assessment (<span class=\"cmd-inline\">winsat formal</span>). The base index (WinSPR) is the value of the lowest component; the central score is the average of the 5 sub-scores.",
    winsat_admin:"\u26a0 Without administrator privileges: you can view the scores, but launching a new assessment requires elevation.",
    winsat_spr:"Windows base index (WinSPR): ",
    winsat_saving:"Querying the saved WinSAT scores\u2026",
    winsat_no_eval:"Windows has no registered assessment yet (or the last one did not score any component). Click \"Run assessment (winsat formal)\" to generate one.",
    winsat_running:"Running: winsat formal \u2014 refreshes automatically when it finishes",
    winsat_done:"WinSAT assessment finished \u2014 duration ",
    winsat_aria:"WinSAT average score",
    winsxs_title:"Obsolete Windows components (WinSxS)",
    winsxs_desc:"Runs <span class=\"cmd-inline\">DISM /Online /Cleanup-Image /StartComponentCleanup</span> in the background to remove superseded components from the Windows component store. It may take several minutes and requires administrator privileges. DISM calculates by itself which space is recoverable.",
    winsxs_safe_note:"\u2139 Safe deep cleanup: DSTForge never touches cookies, passwords or browser sessions; only regenerable caches, the Recycle Bin and the components you choose.",
    winsxs_running:"Running: obsolete components cleanup (WinSxS)",
    winsxs_done:"Task \"WinSxS\" finished \u2014 code ",
    act_title:"Available updates",
    act_desconocidas_tip:"Includes packages whose installed version winget does not know (they appear as \"Unknown\"/\"Desconocida\")",
    act_mostrar_desconocidas:"Show unknown versions",
    act_buscar_ph:"Search program or ID\u2026",
    act_chk_todo_tip:"Select everything visible (truncated IDs are not included)",
    actual_th:"Current",
    disponible_th:"Available",
    act_stopping_pkg:"Stopping after the current package\u2026",
    copiar_cmd_tip:"Copy the command to the clipboard",
    copy_cmd_btn:"Copy command",
    rec_title:"Install recommended apps",
    rec_btn_tip:"Installs the checked apps with winget (latest official version, silently)",
    rec_btn:"Install selected",
    rec_catalog_note:"Official apps installed with winget (latest version, silently). The backend only accepts IDs from this closed catalog: check the ones you want and click \"Install selected\".",
    rec_loading:"Querying the recommended apps catalog\u2026",
    rec_winget_nodrv:"winget unavailable: app installation not possible.",
    drv_no_version:"No version",
    drv_win_connection_tip:"Windows connection",
    drv_bios_note:"\u26a0 Update the BIOS only from the official manufacturer portal, with the machine stably powered and without interrupting the process.",
    drv_loading:"Analyzing hardware: single local query of GPU, motherboard, BIOS, network, audio and drives\u2026",
    drv_hint:"Click \"Analyze hardware\" to query driver and firmware versions (read-only: nothing is downloaded).",
    drv_empty_inv:"The inventory returned no recognizable components.",
    drv_title:"Drivers and firmware auditor (official links)",
    drv_open_tip:"Open the official manufacturer portal in the default browser",
    drv_note:"\u2139 DSTForge only queries local versions and links to official manufacturer portals; it never downloads or flashes drivers or BIOS automatically.",
    bloat_quitar_tail:". You can reinstall it at any time with \"Reinstall\" or from the Microsoft Store.\">Remove</button>",
    rec_amdnr_saved:"\u2713 AMDNR Launcher is saved in <b>",
    rec_amdnr_saved_tail:"</b> (Downloads root, no subfolders).",
    td_vacio_tracert:"Querying TCP connections\u2026",
    td_vacio_conexiones:"No connection data.",
    td_vacio_filtro:"No connection matches the filter.",
    http_invalida:"Invalid server response (HTTP ",
    err403_admin_pfx:"\u26a0 Requires administrator privileges: ",
    err403_origen_pfx:"\u26a0 Request rejected for security (origin/content not allowed): ",
    err403_token:"\u26a0 Invalid or expired session: reload the page and try again.",
    err403_sin_admin_pfx:"\u26a0 Without administrator privileges: ",
    smart_alerta:"Warning",
    disk_usados_sep:" used \u00b7 ",
    disk_libres_de:" free of ",
    of_sep:" of ",
    restantes_close:" remaining)",
    ia_auditor_sub:"Incomplete downloads, orphan shards and multiple quantizations \u2014 informational only; sending to the Recycle Bin is recoverable",
    descargas_incompletas:"Incomplete downloads",
    variantes_pfx:"Variants: ",
    enviar_pfx:"Send ",
    enviando:"Sending\u2026",
    fallo_desconocido:"unknown failure",
    antiguedad:"age",
    red_info_sub:"Active network adapter and IP configuration",
    puerta_enlace:"Gateway",
    conectado:"Connected",
    rounds_suffix:" round(s).",
    restaurando:"Restoring\u2026",
    aplicando:"Applying\u2026",
    conexiones_suffix:" connections",
    destino_lbl:"Destination:",
    probar_btn:"Test",
    ejecutando:"Running\u2026",
    usados_de:" used of ",
    nucleos_logicos:" logical cores \u00b7 ",
    carga_instantanea:"instantaneous load (0.4 s sampling)",
    encendido:"Uptime",
    procesos_campo:"Processes",
    descargando:"Discharging",
    pct_desconocido:"Unknown percentage",
    consultando_procesos:"Querying active processes\u2026",
    cerrando:"Closing\u2026",
    protegido:"Protected",
    finalizar_proceso:"End task",
    reiniciando:"Restarting\u2026",
    close_paren_pfx:"\u00bb (",
    consultando_servicios:"Querying Windows services\u2026",
    filtro_tareas:"Tasks",
    inicio_deshabilitar:"Disable",
    inicio_habilitar:"Enable",
    mant_confirm_tail:") may take several minutes to complete.\n\n",
    no_cierres_dstforge:"Do not close DSTForge while it runs. Continue?",
    lanzando:"Launching\u2026",
    mant_error_iniciar:"Error starting maintenance: ",
    winsxs_error_iniciar:"Error starting the WinSxS cleanup: ",
    bloat_confirm_tail:").\n\n",
    evaluando:"Evaluating\u2026",
    winsat_eval_now:"Run assessment (winsat formal)",
    winsat_no_data:"No WinSAT data yet.",
    winsat_err:"Could not read Win32_WinSAT: ",
    winsat_hide_details:"Hide details \u25b4",
    winsat_show_details:"Show details \u25be",
    winsat_confirm_l1:"Windows performance assessment (winsat formal)\\n\\n",
    winsat_confirm_l2:"Launches the full performance assessment in the background.\\n\\n",
    winsat_confirm_l3:"\u00b7 Takes 1 to 3 minutes (longer on slow machines).\\n",
    winsat_confirm_l4:"\u00b7 Requires administrator privileges.\\n",
    winsat_confirm_l5:"\u00b7 Do not close DSTForge while it runs; the scores refresh when it finishes.\\n\\n",
    winsat_error_iniciar:"Error starting the WinSAT assessment: ",
    winsxs_confirm_l1:"Obsolete Windows components cleanup (WinSxS)\n\n",
    winsxs_confirm_l2:"DISM /Online /Cleanup-Image /StartComponentCleanup removes superseded components from the component store. It may take several minutes (even over an hour on systems with many accumulated updates).\n\n",
    winsxs_confirm_l3:"Do not close DSTForge while it runs. Administrator required.\n\n",
    winget_no_disponible:"winget not available",
    consultando_winget:"querying winget\u2026",
    act_1_disponible:"1 available",
    act_disponibles:" available(s)",
    act_mostrando:" \u00b7 showing ",
    act_truncated_id:"Truncated ID",
    act_no_list:"Click \"Check for updates\" to query winget.",
    act_all_up_to_date:"No updates available: everything is up to date.",
    act_no_match:"No program matches the current filter.",
    unidad_paquetes:"packages",
    progreso_actualizaciones:"Update progress",
    procesados_suffix:" processed",
    deteniendo_ellipsis:"Stopping\u2026",
    detener_cola:"Stop queue",
    cancelada:"Cancelled",
    completada:"Completed",
    instalados_suffix:" installed",
    actualizados_suffix:" updated",
    fallo:"FAIL",
    rec_winget_missing:"winget is not available on this machine: nothing from the catalog can be installed.",
    rec_catalog_err:"The catalog could not be loaded.",
    instalar_seleccionadas_pfx:"Install selected (",
    rec_winget_err:"\u26a0 winget is not available on this machine.",
    rec_catalog_err_pfx:"\u26a0 Error loading the catalog: ",
    drv_inventory_err:"Could not get the inventory: ",
    drv_gpu:"Graphics card (GPU)",
    drv_placa_bios:"Motherboard & BIOS",
    drv_red_audio:"Network & audio",
    drv_almacenamiento:"Storage (firmware)",
    drv_analyzing:"Analyzing\u2026",
    drv_analyze:"Analyze hardware",
    drv_inv_err2:"Could not query the hardware inventory.",
    drv_timeout:"\u26a0 Timeout querying the hardware inventory. Try again.",
    apps_procesadas:" apps processed",
    instaladas_suffix:" installed",
    activada:"enabled",
    desactivada:"disabled",
    ocupa_actualmente:"\n\nCurrently occupying ",
    rest_title:"Restore points",
    tweaks_title:"Windows 11 tweaks",
    tweak_err_admin_tail:"\": requires administrator privileges (writes policies in HKLM). ",
    tweak_err_tail:"\": ",
    carga_cpu:"CPU load",
    act_truncated:"truncated",
    act_winget_loading:"Querying winget (winget upgrade --include-unknown)\u2026",
    err_quote_open:"\u26a0 \"",
    probando:"Testing\u2026",
    cat_interfaz:"Interface",
    cat_privacidad:"Privacy",
    cat_rendimiento:"Performance",
    cat_windows_ai:"Windows AI",
    dns_origen_estatico:"Static",
    dns_origen_estatico_manual:"Static (manual)",
    drv_al_dia:"Up to date",
    drv_antiguo:"Outdated (18m+)",
    drv_reciente:"Recent",
    ev_cat_apagado:"Unexpected shutdown",
    ev_cat_error_critico:"Critical system error",
    ev_cat_kernelpower:"Kernel-Power",
    ev_cat_sistema:"System event",
    ev_cat_tdr:"Graphics driver restart (TDR)",
    ev_exp_1001:"Critical failure recorded (BSOD/BugCheck or Windows error report).",
    ev_exp_41:"The machine restarted unexpectedly: power loss, forced shutdown or panic without a dump.",
    ev_exp_4101:"The graphics driver stopped responding and Windows restarted it (TDR): the screen flickered or froze for a moment.",
    ev_exp_6008:"The event log indicates the system shut down unexpectedly.",
    ev_exp_default:"Critical event recorded in the event viewer.",
    ev_sev_advertencia:"Warning",
    ev_sev_critica:"Critical",
    inicio_activo:"Active",
    inicio_deshabilitado:"Disabled",
    mrc_dism_check_d:"Quick check of the image log: detects known damage in seconds.",
    mrc_dism_check_t:"Quick image review",
    mrc_dism_restore_d:"Repairs the system image using Windows Update. May take several minutes.",
    mrc_dism_restore_t:"Repair system image",
    mrc_dism_scan_d:"Explores the full system image for damaged components (slower).",
    mrc_dism_scan_t:"Deep image scan",
    mrc_limpiar_cache_iconos_c:"The icon and thumbnail cache will be deleted; it regenerates automatically when the Desktop reloads.\n\nContinue?",
    mrc_limpiar_cache_iconos_d:"Deletes corrupt icon and thumbnail caches (iconcache_*.db / thumbcache_*.db).",
    mrc_limpiar_cache_iconos_t:"Clear icon cache",
    mrc_purgar_ram_standby_c:"The standby memory cache will be purged to free RAM without closing applications.\n\nRequires administrator privileges.\n\nContinue?",
    mrc_purgar_ram_standby_d:"Clears Windows standby memory (NtSetSystemInformation) without closing any application and reports the MB freed. Requires administrator.",
    mrc_purgar_ram_standby_t:"Purge standby RAM",
    mrc_purgar_windows_update_c:"Windows Update will stop, the download cache will be cleared and the service restarted. Requires administrator privileges.\n\nContinue?",
    mrc_purgar_windows_update_d:"Empties SoftwareDistribution\\Download by stopping wuauserv (fixes stuck downloads). Requires administrator.",
    mrc_purgar_windows_update_t:"Purge Windows Update cache",
    mrc_reiniciar_audio_c:"The system audio services will restart. Requires administrator privileges.\n\nContinue?",
    mrc_reiniciar_audio_d:"Restarts the \"Windows Audio\" service (Audiosrv). Requires administrator.",
    mrc_reiniciar_audio_t:"Restart audio",
    mrc_reiniciar_explorer_c:"explorer.exe will restart: the taskbar and Explorer windows will close and reopen.\n\nContinue?",
    mrc_reiniciar_explorer_d:"Reloads the taskbar, Desktop and File Explorer (useful if they freeze).",
    mrc_reiniciar_explorer_t:"Restart Explorer",
    mrc_reparar_sistema_c:"The Windows image repair will run with DISM and a system file scan with SFC, in the background (may take 20-40 min).\n\nTrack the progress in the \"Windows Maintenance and Repair\" card.\n\nRequires administrator privileges.\n\nContinue?",
    mrc_reparar_sistema_d:"Runs DISM /RestoreHealth and SFC /scannow in the background (20-40 min). Progress is tracked in \"Windows Maintenance and Repair\". Requires administrator.",
    mrc_reparar_sistema_t:"Repair system (DISM + SFC)",
    mrc_sfc_d:"Scans protected system files and repairs any that are damaged or corrupt.",
    mrc_sfc_t:"Check integrity",
    plan_ahorro:"Power saver",
    plan_alto_rendimiento:"High performance",
    plan_equilibrado:"Balanced",
    plan_maximo:"Ultimate Performance",
    reccat_desarrollo:"Development & AI",
    reccat_ia:"AI & Assistants",
    reccat_juegos:"Games & streaming",
    reccat_navegadores:"Browsers",
    reccat_terminal:"Terminal & command line",
    reccat_terminal_d:"Terminal and command-line apps (CLI): they run from a console (PowerShell, CMD or Windows Terminal); they have no window of their own.",
    reccat_utilidades:"Essential utilities",
    srv_audiosrv:"Windows Audio",
    srv_bthserv:"Bluetooth Support Service",
    srv_desconocido:"Unknown",
    srv_detenido:"Stopped",
    srv_deteniendo:"Stopping",
    srv_dnscache:"DNS Client",
    srv_en_ejecucion:"Running",
    srv_iniciando:"Starting",
    srv_nota_dnscache:"Windows protects the restart of this service",
    srv_pausado:"Paused",
    srv_spooler:"Print Spooler",
    srv_wsearch:"Windows Search",
    srv_wuauserv:"Windows Update",
    sub_desarrollo:"Development",
    sub_gpu:"GPU Shaders",
    sub_navegadores:"Browsers",
    sub_sistema:"System",
    tweak_busqueda_web_d:"Start menu search queries only the local machine, without Bing web suggestions.",
    tweak_busqueda_web_t:"Disable web search (Bing) in the Start menu",
    tweak_copilot_d:"Hides and disables Copilot in Windows via the TurnOffWindowsCopilot=1 policy.",
    tweak_copilot_t:"Disable Copilot",
    tweak_efectos_d:"Turns off interface transparency effects (EnableTransparency=0): Windows responds faster with fewer animations.",
    tweak_efectos_t:"Reduce visual effects (no transparency)",
    tweak_hags_d:"Turns on hardware-accelerated GPU scheduling (requires restarting the machine).",
    tweak_hags_t:"Hardware-accelerated GPU scheduling (HAGS)",
    tweak_menu_contextual_d:"Brings back the full classic context menu (requires restarting Windows Explorer).",
    tweak_menu_contextual_t:"Classic Windows 11 context menu",
    tweak_modo_juego_d:"Turns Windows automatic Game Mode on or off (GameBar\\AutoGameModeEnabled).",
    tweak_modo_juego_t:"Windows Game Mode",
    tweak_recall_d:"Turns off Windows AI data analysis (DisableAIDataAnalysis=1): Recall no longer captures screen snapshots.",
    tweak_recall_t:"Disable Recall (AI data analysis)",
    tweak_sin_historial_d:"Turns off activity history and cross-device task resume (EnableActivityFeed=0, machine policy).",
    tweak_sin_historial_t:"No activity history or timeline",
    tweak_sin_publicidad_d:"Turns off the Windows advertising ID and suggested/sponsored content in the Start menu (AdvertisingInfo and ContentDeliveryManager).",
    tweak_sin_publicidad_t:"No ads or advertising ID in Start",
    tweak_sugerencias_d:"Removes \"Suggestions\" and sponsored content from the Start menu and Settings (ContentDelivery).",
    tweak_sugerencias_t:"Disable suggestions and sponsored content in Start",
    tweak_telemetria_d:"Limits the diagnostic data Windows sends to Microsoft to the minimum level (AllowTelemetry=0).",
    tweak_telemetria_t:"Minimal diagnostic telemetry",
    gb_usados:" GB used",
    componente_s:" component(s)",
    fecha_desconocida:"unknown date",
    personalizado_ellipsis:"Custom\u2026",
    cat_comprimidos_ext:"Compressed (.zip/.rar/.7z\u2026)",
    cat_instaladores_ext:"Installers (.exe/.msi)",
    analizando:"Analyzing\u2026",
    liberados_sep:" freed, ",
    detalle_log:". See dstforge_log.txt for details.",
    seleccionado_s:" selected \u00b7 ",
    modelo_s:" model(s) \u00b7 ",
    incompleto_s:" incomplete(s) \u00b7 ",
    rondas_lbl:"Rounds:",
    ronda:"round",
    sin_mensaje:"no message",
    reporte_exportado:"Report exported (",
    modo_privacidad_suf:" in privacy mode.",
    exportar:"Export",
    proc_mon_title:"Process monitor and RAM assistant",
    volver_equilibrado:"Back to Balanced",
    val_activado:"enabled",
    val_desactivado:"disabled",
    val_desconocido:"unknown",
    smart_temperatura:"Temperature",
    smart_desgaste:"Wear",
    smart_reserva:"Available spare",
    smart_horas:"Power-on hours",
    smart_lecturas:"Total reads",
    smart_ciclos:"Power-on cycles",
    smart_errores_rw:"Read / write errors",
    smart_errores_medios:"Media errors",
    smart_temp_aviso:"Temp. warning time",
    desgaste_2:"Wear ",
    act_actualizar_sel:"Update selected",
    instalada_s:" installed",
    seleccionada_s:" selected",
    drv_inv_err_hw:"\u26a0 Error querying hardware inventory: ",
    placa_base:"Motherboard",
    crear_punto_ahora:"Create restore point now",
    bloat_title:"Optional Windows apps (Bloatware)",
    respaldos_exportados:"Backups exported (",
    exportar_respaldos:"Export backups (.zip)",
    winsxs_btn:"Clean up obsolete components",
    winsat_cpu:"Processor (CPU)",
    instalando_prefix:"Installing: ",
    inicio_contador_act:"{n} active \u00b7 ",
    inicio_contador_des:"{n} disabled",
    restaurar_valores_originales:"Restore original values",
    // v2.1 quick wins (I3/I4): new i18n keys
    red_banda:"Band",
    red_canal:"Channel",
    red_dns_personalizado_lbl:"Custom DNS (IPv4, e.g. 94.140.14.14):",
    red_medir_dns:"Measure DNS",
    red_midiendo:"Measuring\u2026",
    prog_generando:"Generating\u2026",
    prog_activando:"Enabling\u2026",
    prog_revirtiendo:"Reverting\u2026",
    procesos_activos_suf:" running",
    asist_ram_resumen:"Available: {disp} \u00b7 Estimated recoverable: {rec} (\u2192 {libres} free)",
    drv_unidades_pref:"Drives: ",
    prog_abriendo:"Opening\u2026",
    prog_desbloqueando:"Unlocking\u2026",
    prog_creando:"Creating\u2026",
    prog_quitando:"Removing\u2026",
    prog_exportando:"Exporting\u2026",
    prog_respaldando:"Backing up\u2026",
    ia_respaldar_config_btn:"Back up AI config (Strata + OpenCode)",
    config_ia_respaldada:"AI config backed up",
    store_ficha_pref:"Official Microsoft Store page: ",
    store_desinstala_pref:"Uninstall ",
    store_consultando_appx:"Querying Get-AppxPackage\u2026",
    todos_los_discos:"All drives",
    salud_healthy:"Healthy",
    salud_warning:"Warning",
    salud_unhealthy:"Unhealthy",
    // v2.3: configuration and backup (export/import .json)
    cfg_title:"Configuration and backup",
    cfg_sub:"Export and import your interface preferences, Windows tweaks and scan history in a versioned .json.",
    cfg_exportar_btn:"Export configuration (.json)",
    cfg_importar_btn:"Import configuration (.json)",
    cfg_export_ok:"Configuration exported ({nombre}).",
    cfg_export_err:"Could not export the configuration: ",
    cfg_import_invalid:"The file is not a valid DSTForge configuration (schema_version 1 required): ",
    cfg_import_resumen:"Will be imported:",
    cfg_import_ui:"Interface preferences",
    cfg_import_tw:"{n} Windows tweak§1§{n} Windows tweaks",
    cfg_import_tw_aplicados:"{n} tweak applied§1§{n} tweaks applied",
    cfg_import_hist_chk:"Include scan history ({n} records)",
    cfg_import_aplicar:"Apply import",
    cfg_import_cancel:"Discard",
    cfg_import_done:"Import completed. Interface preferences: {ui} · {tw} · History: {hist}.",
    cfg_si:"yes",
    cfg_no:"no",
    cfg_omitidos_admin:"Skipped for lack of administrator rights: {lista}. Run DSTForge as administrator to apply them.",
    cfg_errores:"Errors: ",
    // v2.5: about and updates (MANUAL check, never automatic)
    about_title:"About and updates",
    about_sub:"Installed DSTForge version and optional release check on GitHub.",
    about_version_lbl:"Installed version",
    about_offline_note:"DSTForge is 100% offline by default: it never connects to the Internet at startup or in the background. This check only runs when you press «Check for updates».",
    about_check_btn:"Check for updates",
    about_checking:"Checking…",
    about_al_dia:"Up to date: this is the latest published version.",
    about_nueva:"New version available: {version}",
    about_nueva_publicada:"Published on {fecha}",
    about_error:"Could not check: ",
    about_respuesta_inesperada:"Unexpected server response",
    about_abrir:"Open the release in your browser",
    about_abrir_err:"Could not open the browser: ",
    // v2.3: quick profiles
    perfiles_title:"Quick profiles",
    perfiles_sub:"One-click tweak sets. Each change backs up its exact original state: «Restore original values» reverses the profile.",
    perfiles_cargando:"Loading the profiles…",
    perfiles_err:"Could not read the profiles: ",
    perfiles_reversibilidad:"Note: «Restore original values» returns ALL tweaks to their exact previous state (per dstforge_tweaks_backup.json).",
    perfil_gaming:"Gaming",
    perfil_gaming_desc:"Performance: Game Mode, HAGS, fewer visual effects and a Start menu without suggestions or ads.",
    perfil_privacidad:"Privacy",
    perfil_privacidad_desc:"Maximum privacy: minimal telemetry, no ads, no activity history, no Copilot or Recall.",
    perfil_equilibrado:"Balanced",
    perfil_equilibrado_desc:"Gentle and 100% admin-free: Game Mode and a clean Start menu, without touching HAGS or Copilot.",
    perfil_aplicar:"Apply",
    perfil_aplicando:"Applying…",
    perfil_requiere_admin:"Requires administrator",
    perfil_admin_tip:"Some tweaks in this profile write HKLM policies and require running as administrator; the rest still apply.",
    perfil_ya_activos:"{n} of {t} already active",
    perfil_confirmar:"Profile «{nombre}» ({n} tweaks) will be applied. Each change backs up its exact original state and «Restore original values» reverses it.\n\nContinue?",
    perfil_ok:"Profile applied: {n} tweak§1§Profile applied: {n} tweaks.",
    perfil_err:"Could not apply the profile: ",
  },
};
/// Traducción de `clave` al idioma activo con fallback a ES y a la propia
/// clave; `vars` sustituye `{nombre}` por su valor. NUNCA se usa para la
/// salida cruda de comandos del sistema (se traduce solo la UI).
function t(clave,vars){
  const dic=I18N[IDIOMA]||I18N.es;
  let s=dic[clave];
  if(s===undefined)s=I18N.es[clave];
  if(s===undefined)s=clave;
  if(vars){
    for(const k in vars){
      s=s.split("{"+k+"}").join(String(vars[k]));
    }
  }
  return s;
}
/// Alias ESTABLE de `t` para los renders que declaran una variable local `t`
/// (la tarjeta <section> que construyen): esta referencia se captura una sola
/// vez al cargar el script, así el shadowing local nunca rompe las traducciones.
const TR=(clave,vars)=>t(clave,vars);
/// I13: plural correcto. Resuelve los literales «(s)»/«(es)» de las claves
/// i18n: n===1 elige la forma singular, si no la plural (en ES y EN la forma
/// plural regular añade «s»). Para frases con concordancia verbal el valor
/// de la clave guarda «singular§1§plural» y se devuelve la variante entera.
function plural(s,n){ return String(s).replace(/\(e?s\)/g,n===1?"":"s"); }
function TRP(clave,n,vars){
  const s=TR(clave,vars);
  const m=s.split("\u00a71\u00a7");
  if(m.length===2)return n===1?m[0]:m[1];
  return plural(s,n);
}
/// Pinta todos los textos estáticos marcados con data-i18n* y actualiza
/// `document.documentElement.lang`. Los textos dinámicos se traducen con
/// t() dentro de sus funciones de render y se repintan con renderTabs().
function aplicarI18nEstatico(){
  try{
    if(document&&document.documentElement)document.documentElement.lang=IDIOMA;
    document.querySelectorAll("[data-i18n]").forEach(el=>{ el.textContent=t(el.getAttribute("data-i18n")); });
    document.querySelectorAll("[data-i18n-title]").forEach(el=>{ el.title=t(el.getAttribute("data-i18n-title")); });
    document.querySelectorAll("[data-i18n-placeholder]").forEach(el=>{ el.placeholder=t(el.getAttribute("data-i18n-placeholder")); });
    document.querySelectorAll("[data-i18n-aria]").forEach(el=>{ el.setAttribute("aria-label",t(el.getAttribute("data-i18n-aria"))); });
  }catch(e){ /* entornos de prueba sin DOM: cosmético */ }
}
/// Carga las 5 preferencias desde GET /api/ui/preferencias (fuente única de
/// verdad; nunca localStorage). Ante cualquier fallo se conservan los defaults.
async function cargarPreferencias(){
  try{
    const r=await apiGet("/api/ui/preferencias",8000);
    if(r&&typeof r==="object"){
      if(r.idioma==="es"||r.idioma==="en")PREFS.idioma=r.idioma;
      if(r.posicion_pestanas==="arriba"||r.posicion_pestanas==="izquierda")PREFS.posicion_pestanas=r.posicion_pestanas;
      if(typeof r.transparencia==="boolean")PREFS.transparencia=r.transparencia;
      if(r.modo_ui==="normal"||r.modo_ui==="avanzado")PREFS.modo_ui=r.modo_ui;
      if(typeof r.auto_escanear==="boolean")PREFS.auto_escanear=r.auto_escanear;
      if(typeof r.bienvenida_vista==="boolean")PREFS.bienvenida_vista=r.bienvenida_vista;
      // v2.5: bandeja del sistema opcional (arranca en false).
      if(typeof r.minimizar_a_bandeja==="boolean")PREFS.minimizar_a_bandeja=r.minimizar_a_bandeja;
    }
  }catch(e){ /* sin servidor accesible: defaults */ }
}
/// Actualización PARCIAL en el servidor (POST /api/ui/preferencias): solo se
/// mandan las claves presentes; el backend valida estrictamente y conserva el
/// resto. Al éxito se sincroniza la copia local PREFS.
async function guardarPreferencias(parcial){
  try{
    const r=await api("/api/ui/preferencias",parcial||{});
    if(r&&typeof r==="object"){
      for(const k of ["idioma","posicion_pestanas","transparencia","modo_ui","auto_escanear","bienvenida_vista","minimizar_a_bandeja"]){
        if(r[k]!==undefined)PREFS[k]=r[k];
      }
    }
  }catch(e){ /* la UI ya refleja el cambio local; se reintentará en el próximo cambio */ }
}
/// Aplica idioma, posición de pestañas, transparencia y modo UI a la UI viva.
function aplicarPreferenciasUI(){
  IDIOMA=(PREFS.idioma==="en")?"en":"es";
  aplicarI18nEstatico();
  try{
    if(document&&document.body&&document.body.classList){
      document.body.classList.toggle("nav-izquierda",PREFS.posicion_pestanas==="izquierda");
      document.body.classList.toggle("sin-transparencia",!PREFS.transparencia);
    }
  }catch(e){ /* cosmético */ }
  try{ aplicarModoUi(PREFS.modo_ui); }catch(e){ /* cosmético */ }
  sincronizarControlesOpciones();
}
/// Refleja el estado actual de PREFS en los controles del popover.
function sincronizarControlesOpciones(){
  try{
    document.querySelectorAll("#segIdioma .popover-op").forEach(b=>{
      b.classList.toggle("activo",b.getAttribute("data-idioma")===PREFS.idioma);
    });
    document.querySelectorAll("#segPosicion .popover-op").forEach(b=>{
      b.classList.toggle("activo",b.getAttribute("data-posicion")===PREFS.posicion_pestanas);
    });
    const ct=$("chkTransparencia"); if(ct)ct.checked=!!PREFS.transparencia;
    const ca=$("chkAutoEscanear"); if(ca)ca.checked=!!PREFS.auto_escanear;
    // v2.5: la bandeja se refleja tanto en el popover como en la tarjeta de
    // Ajustes (mismo id en los dos sitios: se sincronizan ambos).
    document.querySelectorAll('input[id="chkMinimizarBandeja"]').forEach(c=>{
      c.checked=!!PREFS.minimizar_a_bandeja;
    });
  }catch(e){ /* cosmético */ }
}

// ---- Herramientas de gestión de almacenamiento ------------------------------
// PESADOS: buscador de archivos pesados (carpeta, tamaño mínimo, categoría)
//   con sondeo en segundo plano (timer).
// DUPS: análisis de duplicados; DUPS.sel guarda las rutas marcadas para enviar
//   a la Papelera con la regla de oro «conservar al menos una copia por grupo».
// RESTOS: restos tras desinstalar una aplicación (AppData/ProgramData).
const PESADOS={ruta:"",minMB:"500",custom:"",categoria:"todo",estado:null,timer:null};
const DUPS={ruta:"",estado:null,timer:null,sel:new Set(),msg:null};
const RESTOS={nombre:null,cargando:false,items:null,sel:new Set(),msg:null};
function fmtBytes(n){ n=Number(n)||0; const u=["B","KB","MB","GB","TB","PB"]; let i=0; while(i<u.length-1&&Math.abs(n)>=1024){n/=1024;i++;} return (i===0?Math.round(n):n.toFixed(1))+" "+u[i]; }
// Separador de miles SIEMPRE activo (v1.1): 1.531, 5.556 y 1.234.567 se
// formatean igual que los números de 5+ dígitos (useGrouping:"always").
// v2.1 (I5): el locale sigue al idioma activo (en-US en inglés, es-ES en español).
function LOC_IDIOMA(){ return IDIOMA==="en"?"en-US":"es-ES"; }
function fmtNum(n){ return Number(n||0).toLocaleString(LOC_IDIOMA(),{useGrouping:"always"}); }
function fmtRuta(r){ r=String(r==null?"":r); if(/^[A-Za-z]:$/.test(r))return r+"\\"; return r; }
// Escapa valores dinámicos antes de interpolarlos en cadenas HTML (pestaña
// Sistema): evita inyección de markup cuando se pintan rutas, comandos o
// nombres que contienen &, <, >, " o '.
function esc(v){ return String(v==null?"":v).replace(/&/g,"&amp;").replace(/</g,"&lt;").replace(/>/g,"&gt;").replace(/"/g,"&quot;").replace(/'/g,"&#39;"); }
// Duración en mm:ss (indicador de la tarea de mantenimiento en curso).
function fmtMmSs(seg){ if(seg==null||!isFinite(Number(seg)))return "\u2014"; const s=Math.max(0,Math.floor(Number(seg))); return String(Math.floor(s/60)).padStart(2,"0")+":"+String(s%60).padStart(2,"0"); }
// ¿Valor numérico utilizable? Rechaza null/undefined, "" y cadenas de solo
// espacios, booleanos y texto no numérico. El 0 SÍ es un dato válido.
function _numValido(v){
  if(v==null||typeof v==="boolean")return false;
  if(typeof v==="number")return isFinite(v);
  if(typeof v==="string"){ const s=v.trim(); return s!==""&&isFinite(Number(s)); }
  return false;
}
// Métrica SMART con sufijo (°C, %): entero sin decimales, si no 1 decimal;
// «—» cuando no hay número disponible (0 se muestra explícitamente como «0»).
function fmtSmartVal(v,suf){ if(!_numValido(v))return "\u2014"; const n=Number(v); return (Number.isInteger(n)?String(n):n.toFixed(1))+(suf||""); }
// Entero con separadores locales (horas encendido, errores SMART); «—» sin número.
function fmtEntero(v){ return _numValido(v)?fmtNum(Math.round(Number(v))):"\u2014"; }
// Horas encendido: el sufijo « h» solo se añade con número válido (nunca «— h»).
function fmtHoras(v){ return _numValido(v)?fmtEntero(v)+" h":"\u2014"; }
// Datos escritos / TBW: 1 decimal («12.3 TB»); «—» limpio sin dato (0 sí es
// dato y se muestra como «0.0 TB»).
function fmtTb(v){ if(!_numValido(v))return "\u2014"; return Number(v).toFixed(1)+" TB"; }
async function api(ruta,cuerpo){
  const ctrl=new AbortController();
  const t=setTimeout(()=>ctrl.abort(),60000); // timeout de 60 s
  try{
    const r=await fetch(ruta,{method:"POST",headers:{"Content-Type":"application/json","X-Session-Token":TOKEN},body:JSON.stringify(cuerpo||{}),signal:ctrl.signal});
    const texto=await r.text();
    let datos;
    try{ datos=JSON.parse(texto); }
    catch(e){ throw new Error(TR("http_invalida")+r.status+")"); }
    if(!r.ok){ const e=new Error(datos.error||("Error HTTP "+r.status)); e.status=r.status; e.datos=datos; throw e; }
    return datos;
  }finally{ clearTimeout(t); }
}
// GET con timeout opcional (msTimeout): si se pasa, un AbortController corta
// la petición colgada para que la vista jamás se quede esperando para siempre
// (p. ej. /api/actualizaciones/listar). Sin parámetro, comporta como antes.
async function apiGet(ruta,msTimeout){
  const ctrl=msTimeout?new AbortController():null;
  const t=ctrl?setTimeout(()=>ctrl.abort(),msTimeout):null;
  try{
    const r=await fetch(ruta,ctrl?{signal:ctrl.signal}:undefined);
    if(!r.ok)throw new Error("HTTP "+r.status);
    const texto=await r.text();
    try{ return JSON.parse(texto); }
    catch(e){ throw new Error(TR("http_invalida")+r.status+")"); }
  }finally{ if(t)clearTimeout(t); }
}
// v2.0.x: traducción de los 403 del backend según su `codigo` explícito:
//   requiere_admin   → la acción necesita elevación (HKLM/UAC): NO es un
//                      fallo de seguridad ni de sesión.
//   origen_bloqueado → el gate CSRF de seguridad_post rechazó
//                      Host/Origin/Content-Type (protección DNS-rebinding).
//   token_invalido   → falta o no coincide X-Session-Token (sesión caducada).
// 403 sin codigo (endpoints antiguos): se conserva el mensaje de permisos.
function mensajeError403(err){
  const cod=(err&&err.datos)?err.datos.codigo:null;
  const msg=String(err&&err.message?err.message:err);
  if(cod==="requiere_admin")return TR("err403_admin_pfx")+msg;
  if(cod==="origen_bloqueado")return TR("err403_origen_pfx")+msg;
  if(cod==="token_invalido")return TR("err403_token");
  return TR("err403_sin_admin_pfx")+msg;
}
function tarjeta(titulo,subtitulo){ const t=document.createElement("section"); t.className="tarjeta"; const h=document.createElement("h2"); h.textContent=titulo; t.appendChild(h); if(subtitulo){const s=document.createElement("div");s.className="subtitulo";s.textContent=subtitulo;t.appendChild(s);} return t; }
function filaExpandible(nombre,sub,tamBytes,rutaCompleta,fnExtra){
  const f=document.createElement("div"); f.className="fila";
  const cab=document.createElement("div"); cab.className="fila-cab";
  const info=document.createElement("div"); info.className="fila-info";
  const nom=document.createElement("div"); nom.className="fila-nombre"; nom.textContent=nombre;
  const sb=document.createElement("div"); sb.className="fila-sub"; sb.textContent=sub||"";
  info.appendChild(nom); info.appendChild(sb);
  const tam=document.createElement("div"); tam.className="fila-tam"; tam.textContent=fmtBytes(tamBytes);
  const btn=document.createElement("button"); btn.className="btn-expand"; btn.textContent="\u25b8"; btn.title=TR("mostrar_ruta_completa");
  cab.appendChild(info); cab.appendChild(tam); cab.appendChild(btn);
  f.appendChild(cab);
  const panel=document.createElement("div"); panel.className="panel oculto";
  const inp=document.createElement("input"); inp.className="ruta-input"; inp.value=fmtRuta(rutaCompleta); inp.readOnly=true;
  const bc=document.createElement("button"); bc.className="btn btn-mini"; bc.textContent=TR("copiar_ruta");
  const bo=document.createElement("button"); bo.className="btn btn-mini"; bo.textContent=TR("abrir_ubicacion");
  panel.appendChild(inp); panel.appendChild(bc); panel.appendChild(bo);
  if(fnExtra) fnExtra(panel,f);
  f.appendChild(panel);
  btn.addEventListener("click",()=>{ const abierto=!panel.classList.contains("oculto"); panel.classList.toggle("oculto"); btn.textContent=abierto?"\u25be":"\u25b8"; });
  bc.addEventListener("click",async()=>{ await api("/api/copy_clipboard",{texto:fmtRuta(rutaCompleta)}); bc.textContent=TR("copiado"); bc.classList.add("copiado"); setTimeout(()=>{bc.textContent=TR("copiar_ruta");bc.classList.remove("copiado");},1200); });
  bo.addEventListener("click",()=>api("/api/open_location",{path:fmtRuta(rutaCompleta)}));
  return f;
}

function renderResumen(res){
  const recuperable=(res.recomendaciones||[]).filter(r=>r.nivel==="VACIAR"&&!LIMPIADO.has(r.indice)).reduce((a,r)=>a+r.bytes,0);
  const m=document.createElement("div"); m.className="metricas";
  for(const [etiqueta,valor] of [[t("metric_total"),fmtBytes(res.total_bytes)],[t("metric_archivos"),fmtNum(res.total_archivos)],[t("metric_tiempo"),(Number(res.segundos)||0).toFixed(1)+" s"],[t("metric_recuperable"),fmtBytes(recuperable)]]){
    const c=document.createElement("div"); c.className="metrica";
    const v=document.createElement("div"); v.className="valor"; v.textContent=valor;
    const e=document.createElement("div"); e.className="etiqueta"; e.textContent=etiqueta;
    c.appendChild(v); c.appendChild(e); m.appendChild(c);
  }
  $("contenido").appendChild(m);
  renderComparativa(res);
  renderDiscos(res); renderHistorial(); renderSecciones(res);
  if(SMART_RESUMEN===null&&!SMART_CARGANDO)cargarSmartResumen();
}
function renderComparativa(res){
  // Comparativa contra el escaneo completo anterior (solo si existe historial).
  const ant=res.historial_anterior;
  if(!ant||!ant.categorias)return;
  const t=tarjeta(TR("comparativa_con_el_escaneo_anterior"),TR("escaneo_completo_del")+(ant.fecha||"?"));
  const difTotal=(Number(res.total_bytes)||0)-(Number(ant.total_bytes)||0);
  const linea=document.createElement("div"); linea.className="comparativa-linea";
  const signo=difTotal>=0?"+":"\u2212";
  linea.textContent=TR("metric_total")+": "+signo+fmtBytes(Math.abs(difTotal))+" "+(difTotal>=0?TR("mas"):TR("menos"))+" "+TR("que_escaneo_anterior");
  t.appendChild(linea);
  // Categoría que más subió o bajó (mayor cambio absoluto).
  let cat=null,mayor=-1;
  for(const nom of Object.keys(ant.categorias||{})){
    const d=(res.datos&&res.datos[nom]?res.datos[nom].bytes:0)-(ant.categorias[nom]||0);
    if(Math.abs(d)>mayor){mayor=Math.abs(d);cat={nom,d};}
  }
  for(const nom of Object.keys(res.datos||{})){
    if(ant.categorias&&!(nom in ant.categorias))continue;
    if(ant.categorias&&nom in ant.categorias)continue;
    const d=res.datos[nom].bytes;
    if(d>mayor){mayor=d;cat={nom,d};}
  }
  if(cat&&cat.nom&&mayor>0){
    const sub=cat.d>=0;
    const det=document.createElement("div"); det.className="comparativa-det";
    det.textContent=(sub?TR("la_categoria_que_mas_subio_fue"):TR("la_categoria_que_mas_bajo_fue"))+STOR_CAT_TXT(cat.nom)+" ("+(sub?"+":"\u2212")+fmtBytes(Math.abs(cat.d))+").";
    t.appendChild(det);
  }
  $("contenido").appendChild(t);
}
// ---- Caché ligera S.M.A.R.T. para el Resumen (v1.5.0) ----------------------
// Cruza las letras montadas (d.letras) de GET /api/sistema/discos con cada
// unidad lógica de renderDiscos(res). Es totalmente tolerante a stubs vacíos
// ({ok:true} sin discos) para no lanzar ni provocar re-renderizados espurios.
var SMART_RESUMEN=null;
var SMART_CARGANDO=false;
async function cargarSmartResumen(){
  if(SMART_CARGANDO||SMART_RESUMEN!==null)return;
  SMART_CARGANDO=true;
  try{
    const r=await apiGet("/api/sistema/discos",30000);
    if(r&&r.ok&&Array.isArray(r.discos)){
      SMART_RESUMEN=r.discos;
      if(!SISTEMA.discos)SISTEMA.discos=r;
      if(SMART_RESUMEN.length&&TAB==="resumen"&&RES){
        try{ renderTabs(); }catch(e){ /* tolerante a stubs */ }
      }
    }else{
      SMART_RESUMEN=[];
    }
  }catch(e){ SMART_RESUMEN=[]; }
  finally{ SMART_CARGANDO=false; }
}
function buscarDiscoSmartPorLetra(letra){
  const norm=String(letra||"").trim().toUpperCase().slice(0,2);
  if(!/^[A-Z]:$/.test(norm))return null;
  const lista=Array.isArray(SMART_RESUMEN)?SMART_RESUMEN:((SISTEMA&&SISTEMA.discos&&Array.isArray(SISTEMA.discos.discos))?SISTEMA.discos.discos:[]);
  for(const sd of lista){
    if(!sd||!Array.isArray(sd.letras))continue;
    for(const l of sd.letras){
      if(String(l||"").trim().toUpperCase().slice(0,2)===norm)return sd;
    }
  }
  return null;
}
function estadoSemaforoSmart(sd){
  const salud=String((sd&&sd.salud)||"").trim().toLowerCase();
  const crit=_numValido(sd&&sd.critical_warning)&&Number(sd.critical_warning)>0;
  const errMed=_numValido(sd&&sd.errores_medios)&&Number(sd.errores_medios)>0;
  const temp=_numValido(sd&&sd.temperatura_c)?Number(sd.temperatura_c):null;
  const desg=_numValido(sd&&sd.desgaste_pct)?Number(sd.desgaste_pct):null;
  if(crit||errMed||salud==="unhealthy"||(temp!==null&&temp>=75)||(desg!==null&&desg>=95)){
    return {cls:"err",etiqueta:TR("critico")};
  }
  if(salud==="warning"||(temp!==null&&temp>=65)||(desg!==null&&desg>=80)){
    return {cls:"warn",etiqueta:TR("smart_alerta")};
  }
  return {cls:"ok",etiqueta:salud==="healthy"?TR("salud_healthy"):(sd&&sd.salud?String(sd.salud):"OK")};
}
function construirPildoraSmartResumen(sd){
  const fila=document.createElement("div"); fila.className="smart-resumen-fila";
  const sem=estadoSemaforoSmart(sd);
  const badge=document.createElement("span");
  badge.className="smart-resumen-pill smart-resumen-"+sem.cls;
  const punto=document.createElement("span"); punto.className="smart-resumen-dot";
  const lbl=document.createElement("span"); lbl.textContent="S.M.A.R.T. "+sem.etiqueta;
  badge.appendChild(punto); badge.appendChild(lbl);
  fila.appendChild(badge);
  const partes=[];
  if(_numValido(sd.temperatura_c))partes.push(fmtSmartVal(sd.temperatura_c," \u00b0C"));
  if(_numValido(sd.vida_util_pct))partes.push(TR("vida_util_2")+fmtSmartVal(sd.vida_util_pct,"%"));
  else if(_numValido(sd.desgaste_pct))partes.push(TR("desgaste_2")+fmtSmartVal(sd.desgaste_pct,"%"));
  if(_numValido(sd.tbw_tb))partes.push("TBW "+fmtTb(sd.tbw_tb));
  if(sd.modelo)partes.push(String(sd.modelo));
  if(partes.length){
    const meta=document.createElement("span"); meta.className="smart-resumen-meta";
    meta.textContent=partes.join(" \u00b7 ");
    meta.title=partes.join(" \u00b7 "); // texto completo al pasar el ratón
    fila.appendChild(meta);
  }
  return fila;
}
function renderDiscos(res){
  const t=tarjeta(TR("discos"),TR("uso_actual_de_cada_unidad_fija_escaneo")+fmtRuta(RAIZ_TXT(res.raiz)));
  const g=document.createElement("div"); g.className="discos-grid";
  for(const d of res.discos){
    const pct=d.total?d.usado/d.total*100:0;
    const div=document.createElement("div"); div.className="disco";
    const cab=document.createElement("div"); cab.className="disco-cab";
    const l=document.createElement("span"); l.textContent=fmtRuta(d.letra);
    const p=document.createElement("span"); p.textContent=pct.toFixed(0)+TR("usado");
    cab.appendChild(l); cab.appendChild(p);
    const bar=document.createElement("div"); bar.className="disco-barra";
    const relleno=document.createElement("div"); relleno.className="disco-relleno";
    relleno.style.width=Math.min(100,pct)+"%";
    relleno.style.background=pct>90?"#ff453a":pct>75?"#ff9f0a":"#30d158";
    bar.appendChild(relleno);
    const txt=document.createElement("div"); txt.className="disco-txt";
    txt.textContent=fmtBytes(d.usado)+TR("disk_usados_sep")+fmtBytes(d.libre)+TR("disk_libres_de")+fmtBytes(d.total);
    div.appendChild(cab); div.appendChild(bar); div.appendChild(txt);
    const sd=buscarDiscoSmartPorLetra(d.letra);
    if(sd)div.appendChild(construirPildoraSmartResumen(sd));
    g.appendChild(div);
  }
  t.appendChild(g); $("contenido").appendChild(t);
}
function renderSecciones(res){
  const secciones=Object.entries(res.datos).filter(([k,v])=>v.bytes>0)
    .sort((a,b)=>b[1].bytes-a[1].bytes);
  if(!secciones.length) return;
  // v2.0.x: los escaneos de UNIDAD incluyen «Espacio disponible» (suma de
  // libre de res.discos) como segmento/ fila propia; los escaneos de una
  // sola carpeta no lo muestran. En escaneos de unidad los anchos y % se
  // recalculan sobre (suma de secciones + espacio disponible).
  const esDisco=Array.isArray(res.discos)&&res.discos.length>0;
  let libre=0;
  if(esDisco){ for(const d of res.discos) libre+=Number(d.libre)||0; }
  const totalSecc=secciones.reduce((s,[,v])=>s+(v.bytes||0),0);
  const total=esDisco?((totalSecc+libre)||1):(res.total_bytes||1);
  const t=tarjeta(TR("secciones"),TR("distribucion_del_almacenamiento_por_tipo_de_cont"));
  const apilada=document.createElement("div"); apilada.className="apilada";
  for(const [nom,info] of secciones){
    const s=document.createElement("div"); s.className="seg";
    s.style.width=(info.bytes/total*100)+"%";
    s.style.background=COLORES[nom]||"#636366";
    s.title=STOR_CAT_TXT(nom)+": "+fmtBytes(info.bytes);
    apilada.appendChild(s);
  }
  if(esDisco&&libre>0){
    const s=document.createElement("div"); s.className="seg seg-libre";
    s.style.width=(libre/total*100)+"%";
    s.title=TR("espacio_disponible")+": "+fmtBytes(libre);
    apilada.appendChild(s);
  }
  t.appendChild(apilada);
  const tabla=document.createElement("div"); tabla.className="tabla-leyenda";
  for(const c of [TR("seccion"),TR("tamano"),TR("archivos"),"%"]){
    const h=document.createElement("div"); h.textContent=c;
    if(c===TR("seccion")){h.style.textAlign="left";}else{h.classList.add("num");}
    tabla.appendChild(h);
  }
  for(const [nom,info] of secciones){
    const filaNom=document.createElement("div"); filaNom.className="ley-nom";
    const mk=document.createElement("span"); mk.className="muestra"; mk.style.background=COLORES[nom]||"#636366";
    const tx=document.createElement("span"); tx.textContent=STOR_CAT_TXT(nom);
    filaNom.appendChild(mk); filaNom.appendChild(tx); tabla.appendChild(filaNom);
    const b=document.createElement("div"); b.className="num"; b.textContent=fmtBytes(info.bytes); tabla.appendChild(b);
    const a=document.createElement("div"); a.className="num"; a.textContent=fmtNum(info.archivos); tabla.appendChild(a);
    const p=document.createElement("div"); p.className="num pct"; p.textContent=(info.bytes/total*100).toFixed(1)+"%"; tabla.appendChild(p);
  }
  if(esDisco&&libre>0){
    // Fila «Espacio disponible»: muestra con borde ligero discontinuo (CSS
    // .muestra-libre), tamaño formateado, «—» en Archivos y su %.
    const filaNom=document.createElement("div"); filaNom.className="ley-nom";
    const mk=document.createElement("span"); mk.className="muestra muestra-libre";
    const tx=document.createElement("span"); tx.textContent=TR("espacio_disponible");
    filaNom.appendChild(mk); filaNom.appendChild(tx); tabla.appendChild(filaNom);
    const b=document.createElement("div"); b.className="num"; b.textContent=fmtBytes(libre); tabla.appendChild(b);
    const a=document.createElement("div"); a.className="num"; a.textContent="\u2014"; tabla.appendChild(a);
    const p=document.createElement("div"); p.className="num pct"; p.textContent=(libre/total*100).toFixed(1)+"%"; tabla.appendChild(p);
  }
  t.appendChild(tabla); $("contenido").appendChild(t);
}

// ---- Gráfica histórica del almacenamiento (SVG puro, v1.1) -----------------
// Evolución temporal del espacio usado (GB) por unidad, leída de
// dstforge_history.json vía GET /api/historial. Cero librerías externas: SVG
// construido a mano con viewBox responsivo, leyenda por unidad y <title>
// nativos en cada punto (fecha y GB exactos al pasar el cursor).
// Casos límite: 0 registros -> estado discreto; 1 registro -> punto inicial
// + nota breve; 2+ registros -> polilíneas por unidad.
const HIST={datos:null,cargando:false};
const HIST_COLORES=["#0a84ff","#30d158","#ff9f0a","#bf5af2","#64d2ff","#ff375f","#ffd60a","#aeaeb2"];
const HIST_NS="http://www.w3.org/2000/svg";
async function cargarHistorial(){
  if(HIST.cargando||HIST.datos)return; // carga única por sesión
  HIST.cargando=true;
  try{
    const r=await apiGet("/api/historial",20000);
    HIST.datos=(r&&Array.isArray(r.historial))?r.historial:[];
  }catch(e){ HIST.datos=[]; } // error de red: estado vacío, la tarjeta no se congela
  finally{ HIST.cargando=false; }
}
// "YYYY-MM-DD HH:MM:SS" -> "dd/MM/yy" (etiqueta del eje X).
function histFechaCorta(fecha){
  const m=/^(\d{4})-(\d{2})-(\d{2})/.exec(String(fecha||""));
  if(!m)return String(fecha||"");
  return m[3]+"/"+m[2]+"/"+m[1].slice(2);
}
// Etiqueta del eje Y: entero a partir de 10 GB, 1 decimal por debajo.
function histEtiquetaGB(gb){ return gb>=10?gb.toFixed(0):gb.toFixed(1); }
function construirGraficoHistorial(historial){
  const cont=document.createElement("div"); cont.className="hist-cont";
  // El historial se guarda con lo más reciente primero: se invierte para
  // obtener el orden cronológico (izquierda = más antiguo).
  const regs=(Array.isArray(historial)?historial:[]).slice().reverse();
  if(!regs.length){
    const p=document.createElement("div"); p.className="subtitulo";
    p.style.marginBottom="0";
    p.textContent=TR("el_historial_aparecera_aqui_tras_el_primer_escan");
    cont.appendChild(p);
    return cont;
  }
  // Series por unidad: puntos {indice, fecha, gb} en orden cronológico.
  const unidades=[]; const porUnidad={};
  regs.forEach((reg,i)=>{
    for(const d of (reg.discos||[])){
      const letra=String(d.letra||"");
      if(!letra)continue;
      if(!(letra in porUnidad)){ porUnidad[letra]=[]; unidades.push(letra); }
      porUnidad[letra].push({indice:i, fecha:reg.fecha||"", gb:(Number(d.usado)||0)/1073741824});
    }
  });
  // Escala Y: máximo con margen; si todo vale 0, un eje de 1 GB.
  let maxY=0;
  for(const l of unidades)for(const p of porUnidad[l])if(p.gb>maxY)maxY=p.gb;
  if(maxY<=0)maxY=1;
  maxY*=1.15;
  const W=640,H=260,ML=52,MR=14,MT=14,MB=30;
  const svg=document.createElementNS(HIST_NS,"svg");
  svg.setAttribute("viewBox","0 0 "+W+" "+H);
  svg.setAttribute("class","hist-svg");
  svg.setAttribute("role","img");
  svg.setAttribute("aria-label",TR("evolucion_del_espacio_usado_por_unidad_a_lo_larg"));
  const px=(i)=>ML+(W-ML-MR)*(regs.length===1?0.5:i/(regs.length-1));
  const py=(gb)=>MT+(H-MT-MB)*(1-gb/maxY);
  // Rejilla y etiquetas del eje Y (0, 25, 50, 75 y 100 % del máximo).
  for(let k=0;k<=4;k++){
    const gb=maxY*k/4, y=py(gb);
    const line=document.createElementNS(HIST_NS,"line");
    line.setAttribute("x1",ML); line.setAttribute("x2",W-MR);
    line.setAttribute("y1",y); line.setAttribute("y2",y);
    line.setAttribute("stroke","rgba(255,255,255,.08)");
    svg.appendChild(line);
    const txt=document.createElementNS(HIST_NS,"text");
    txt.setAttribute("x",ML-8); txt.setAttribute("y",y+4);
    txt.setAttribute("text-anchor","end");
    txt.setAttribute("fill","#8b93a1"); txt.setAttribute("font-size","11");
    txt.textContent=histEtiquetaGB(gb);
    svg.appendChild(txt);
  }
  // Etiquetas del eje X: primera y última fecha (centrada si hay 1 registro).
  const fechas=regs.map(r=>histFechaCorta(r.fecha));
  const marcas=regs.length===1?[0]:[0,regs.length-1];
  for(const i of marcas){
    const txt=document.createElementNS(HIST_NS,"text");
    txt.setAttribute("x",px(i)); txt.setAttribute("y",H-8);
    txt.setAttribute("text-anchor",regs.length===1?"middle":(i===0?"start":"end"));
    txt.setAttribute("fill","#8b93a1"); txt.setAttribute("font-size","11");
    txt.textContent=fechas[i];
    svg.appendChild(txt);
  }
  // Series: polilínea (2+ puntos por unidad) + círculos con <title> nativo.
  unidades.forEach((letra,idx)=>{
    const pts=porUnidad[letra];
    const color=HIST_COLORES[idx%HIST_COLORES.length];
    if(pts.length>1){
      const poly=document.createElementNS(HIST_NS,"polyline");
      poly.setAttribute("points",pts.map(p=>px(p.indice)+","+py(p.gb)).join(" "));
      poly.setAttribute("fill","none");
      poly.setAttribute("stroke",color);
      poly.setAttribute("stroke-width","2");
      poly.setAttribute("stroke-linejoin","round");
      svg.appendChild(poly);
    }
    for(const p of pts){
      const c=document.createElementNS(HIST_NS,"circle");
      c.setAttribute("cx",px(p.indice)); c.setAttribute("cy",py(p.gb));
      c.setAttribute("r","3.5"); c.setAttribute("fill",color);
      const titulo=document.createElementNS(HIST_NS,"title");
      titulo.textContent=letra+" — "+(p.fecha||"?")+" · "+p.gb.toFixed(1)+TR("gb_usados");
      c.appendChild(titulo);
      svg.appendChild(c);
    }
  });
  cont.appendChild(svg);
  // Leyenda por unidad.
  const ley=document.createElement("div"); ley.className="hist-leyenda";
  unidades.forEach((letra,idx)=>{
    const item=document.createElement("span"); item.className="hist-ley-item";
    const mk=document.createElement("span"); mk.className="muestra";
    mk.style.background=HIST_COLORES[idx%HIST_COLORES.length];
    const tx=document.createElement("span"); tx.textContent=fmtRuta(letra);
    item.appendChild(mk); item.appendChild(tx); ley.appendChild(item);
  });
  cont.appendChild(ley);
  if(regs.length===1){
    const nota=document.createElement("div"); nota.className="subtitulo";
    nota.style.marginTop="10px"; nota.style.marginBottom="0";
    nota.textContent=TR("ejecuta_un_segundo_escaneo_para_ver_la_tendencia");
    cont.appendChild(nota);
  }
  // v1.5.0: resumen discreto de evolución TBW si el historial guarda snapshots SMART.
  const seriesTbw=new Map();
  for(const r of regs){
    if(!r||!Array.isArray(r.smart))continue;
    for(const s of r.smart){
      if(!s||!_numValido(s.tbw_tb))continue;
      const clave=String(s.device_id!=null?("dev"+s.device_id):(s.modelo||"disco"));
      if(!seriesTbw.has(clave))seriesTbw.set(clave,{modelo:s.modelo||TR("disco"),letras:Array.isArray(s.letras)?s.letras:[],valores:[]});
      seriesTbw.get(clave).valores.push(Number(s.tbw_tb));
    }
  }
  if(seriesTbw.size>0){
    const partes=[];
    seriesTbw.forEach(info=>{
      const ini=info.valores[0], fin=info.valores[info.valores.length-1];
      const etq=(info.letras.length?"["+info.letras.join(", ")+"] ":"")+info.modelo;
      if(info.valores.length>1){
        const dif=Math.max(0,fin-ini);
        partes.push(etq+": "+fin.toFixed(2)+" TB (+"+dif.toFixed(2)+" TB)");
      }else{
        partes.push(etq+": "+fin.toFixed(2)+" TB");
      }
    });
    const tbwDiv=document.createElement("div"); tbwDiv.className="hist-smart-tbw";
    tbwDiv.textContent="Escrituras acumuladas (TBW): "+partes.join(" \u00b7 ");
    cont.appendChild(tbwDiv);
  }
  return cont;
}
function renderHistorial(){
  const t=tarjeta(TR("evolucion_del_almacenamiento"),TR("espacio_usado_gb_por_unidad_a_lo_largo_de_los_es"));
  const cuerpo=document.createElement("div"); cuerpo.className="hist-cuerpo";
  if(HIST.datos==null&&!HIST.cargando){
    // Primera carga: placeholder y repintado de la pestaña al llegar los datos.
    cargarHistorial().then(()=>{ try{ if(TAB==="resumen")renderTabs(); }catch(e){ /* el repintado no debe congelar */ } });
  }
  if(HIST.datos!=null){
    cuerpo.appendChild(construirGraficoHistorial(HIST.datos));
  }else{
    const p=document.createElement("div"); p.className="subtitulo";
    p.style.marginBottom="0"; p.textContent=TR("cargando_historial");
    cuerpo.appendChild(p);
  }
  t.appendChild(cuerpo);
  $("contenido").appendChild(t);
}
function renderApps(res){
  const apps=(res.apps||[]).filter(a=>!FILTRO.apps||a.nombre.toLowerCase().includes(FILTRO.apps));
  const t=tarjeta(TR("aplicaciones_y_juegos"),TR("instalacion_datos_de_usuario_appdata_programdata")+fmtNum(apps.length)+TRP("resultado_s",apps.length));
  const busc=document.createElement("div"); busc.className="buscador";
  const inp=document.createElement("input"); inp.type="text"; inp.placeholder=TR("buscar_aplicacion_o_juego"); inp.value=FILTRO.apps;
  inp.addEventListener("input",()=>{FILTRO.apps=inp.value.trim().toLowerCase();VISTO.apps=15;if(TAB==="apps")renderTabs();});
  busc.appendChild(inp); t.appendChild(busc);
  const visibles=apps.slice(0,VISTO.apps);
  for(const a of visibles){
    const mayor=a.componentes[0];
    const tipos=[...new Set(a.componentes.map(c=>APP_TIPO_TXT(c.tipo)))].join(" \u00b7 ");
    t.appendChild(filaExpandible(a.nombre,tipos+" \u2014 "+a.componentes.length+TRP("componente_s",a.componentes.length),a.total,mayor?mayor.ruta:"",(panel)=>{
      // Botón «Buscar restos»: tras desinstalar una app, busca carpetas
      // residuales en %APPDATA%, %LOCALAPPDATA% y %PROGRAMDATA%.
      const b=document.createElement("button"); b.className="btn btn-mini"; b.textContent=TR("buscar_restos");
      b.title=TR("busca_las_carpetas_que_esta_app_deja_atras_en_ap");
      b.addEventListener("click",()=>buscarRestos(a.nombre));
      const nota=document.createElement("span"); nota.className="subtitulo"; nota.style.margin="0 8px";
      nota.textContent=TR("restos_carpetas_residuales_en_appdata_programdat");
      panel.appendChild(b); panel.appendChild(nota);
    }));
  }
  if(apps.length>VISTO.apps){
    const b=document.createElement("button"); b.className="btn btn-mini btn-mostrar";
    b.textContent=TR("mostrar_mas")+Math.min(15,apps.length-VISTO.apps)+TR("of_sep")+(apps.length-VISTO.apps)+TR("restantes_close");
    b.addEventListener("click",()=>{VISTO.apps+=15;renderTabs();});
    t.appendChild(b);
  }
  $("contenido").appendChild(t);
  renderRestosCard($("contenido"));
}
function renderCarpetas(res){
  const carpetas=(res.top_carpetas||[]).filter(([r])=>!FILTRO.carpetas||String(r).toLowerCase().includes(FILTRO.carpetas));
  const t1=tarjeta(TR("carpetas_mas_pesadas"),TR("tamano_recursivo_real_incluye_subcarpetas")+fmtNum(carpetas.length)+TRP("resultado_s",carpetas.length));
  const b1=document.createElement("div"); b1.className="buscador";
  const i1=document.createElement("input"); i1.type="text"; i1.placeholder=TR("buscar_carpeta"); i1.value=FILTRO.carpetas;
  i1.addEventListener("input",()=>{FILTRO.carpetas=i1.value.trim().toLowerCase();VISTO.carpetas=15;if(TAB==="carpetas")renderTabs();});
  b1.appendChild(i1); t1.appendChild(b1);
  for(const [ruta,bytes] of carpetas.slice(0,VISTO.carpetas)){
    t1.appendChild(filaExpandible(fmtRuta(ruta),TR("carpeta_recursiva"),bytes,ruta,null));
  }
  if(carpetas.length>VISTO.carpetas){
    const bb=document.createElement("button"); bb.className="btn btn-mini btn-mostrar";
    bb.textContent=TR("mostrar_mas")+Math.min(15,carpetas.length-VISTO.carpetas)+TR("of_sep")+(carpetas.length-VISTO.carpetas)+TR("restantes_close");
    bb.addEventListener("click",()=>{VISTO.carpetas+=15;renderTabs();});
    t1.appendChild(bb);
  }
  $("contenido").appendChild(t1);
  // El backend serializa `grandes` como objetos {bytes,ruta}; se acepta
  // también el par [bytes,ruta] por compatibilidad con cachés antiguas.
  const gPar=g=>Array.isArray(g)?g:[g&&g.bytes||0,g&&g.ruta||""];
  const grandes=(res.grandes||[]).filter(g=>!FILTRO.grandes||String(gPar(g)[1]).toLowerCase().includes(FILTRO.grandes));
  const t2=tarjeta(TR("archivos_grandes"),TR("mas_de_200_mb_cada_uno")+fmtNum(grandes.length)+TRP("resultado_s",grandes.length));
  const b2=document.createElement("div"); b2.className="buscador";
  const i2=document.createElement("input"); i2.type="text"; i2.placeholder=TR("buscar_archivo"); i2.value=FILTRO.grandes;
  i2.addEventListener("input",()=>{FILTRO.grandes=i2.value.trim().toLowerCase();VISTO.grandes=15;if(TAB==="carpetas")renderTabs();});
  b2.appendChild(i2); t2.appendChild(b2);
  for(const g of grandes.slice(0,VISTO.grandes)){
    const [bytes,ruta]=gPar(g);
    const idx=ruta.lastIndexOf("\\");
    const nombre=idx>=0?ruta.substring(idx+1):ruta;
    const carpeta=idx>0?fmtRuta(ruta.substring(0,idx)):"";
    t2.appendChild(filaExpandible(nombre,carpeta,bytes,ruta,null));
  }
  if(grandes.length>VISTO.grandes){
    const bb=document.createElement("button"); bb.className="btn btn-mini btn-mostrar";
    bb.textContent=TR("mostrar_mas")+Math.min(15,grandes.length-VISTO.grandes)+TR("of_sep")+(grandes.length-VISTO.grandes)+TR("restantes_close");
    bb.addEventListener("click",()=>{VISTO.grandes+=15;renderTabs();});
    t2.appendChild(bb);
  }
  $("contenido").appendChild(t2);
  // Herramientas de gestión: archivos pesados y detector de duplicados.
  renderPesadosCard($("contenido"));
  renderDupsCard($("contenido"));
}

// ===========================================================================
// Gestión de almacenamiento: archivos pesados, duplicados y restos de apps
// ===========================================================================
function almFmtFecha(ms){
  if(!ms||!isFinite(Number(ms)))return TR("fecha_desconocida");
  try{ return new Date(Number(ms)*1000).toLocaleDateString(LOC_IDIOMA(),{year:"numeric",month:"short",day:"numeric"}); }
  catch(e){ return TR("fecha_desconocida"); }
}
function almNombreCarpeta(ruta){
  const r=String(ruta==null?"":ruta).replace(/[\\/]+$/,"");
  const i=Math.max(r.lastIndexOf("\\"),r.lastIndexOf("/"));
  return i>0?r.substring(0,i):r;
}
function almNombreArchivo(ruta){
  const r=String(ruta==null?"":ruta);
  const i=Math.max(r.lastIndexOf("\\"),r.lastIndexOf("/"));
  return i>=0&&i<r.length-1?r.substring(i+1):r;
}

// ---- Buscador de archivos pesados ------------------------------------------
function renderPesadosCard(cont){
  const t=tarjeta(TR("archivos_pesados"),TR("localiza_archivos_grandes_olvidados_por_tamano_m"));
  const fila=document.createElement("div"); fila.className="barra-seleccion alm-ctrl";
  const lbl1=document.createElement("label"); lbl1.className="alm-lbl"; lbl1.textContent=TR("carpeta"); lbl1.htmlFor="pesadosRuta";
  const inp=document.createElement("input"); inp.id="pesadosRuta"; inp.type="text"; inp.className="alm-input";
  const sugerida=(PESADOS.estado&&PESADOS.estado.sugerida)||"";
  inp.placeholder=sugerida||TR("ruta_de_la_carpeta_a_buscar");
  inp.value=PESADOS.ruta;
  inp.addEventListener("input",()=>{PESADOS.ruta=inp.value.trim();});
  const lbl2=document.createElement("label"); lbl2.className="alm-lbl"; lbl2.textContent=TR("minimo"); lbl2.htmlFor="pesadosMin";
  const sel=document.createElement("select"); sel.id="pesadosMin"; sel.className="alm-sel";
  for(const [v,txt] of [["100","\u2265 100 MB"],["500","\u2265 500 MB"],["1000","\u2265 1 GB"],["custom",TR("personalizado_ellipsis")]]){
    const o=document.createElement("option"); o.value=v; o.textContent=txt; sel.appendChild(o);
  }
  sel.value=PESADOS.minMB;
  const inpC=document.createElement("input"); inpC.id="pesadosCustom"; inpC.type="number"; inpC.min="1"; inpC.step="1";
  inpC.className="alm-num"+(PESADOS.minMB==="custom"?"":" oculto"); inpC.value=PESADOS.custom;
  inpC.title=TR("tamano_minimo_en_mb");
  inpC.addEventListener("input",()=>{PESADOS.custom=inpC.value.trim();});
  sel.addEventListener("change",()=>{
    PESADOS.minMB=sel.value;
    inpC.classList.toggle("oculto",sel.value!=="custom");
  });
  const lbl3=document.createElement("label"); lbl3.className="alm-lbl"; lbl3.textContent=TR("categoria"); lbl3.htmlFor="pesadosCat";
  const selCat=document.createElement("select"); selCat.id="pesadosCat"; selCat.className="alm-sel";
  for(const [v,txt] of [["todo",TR("todas")],["iso","ISO (.iso)"],["comprimidos",TR("cat_comprimidos_ext")],["instaladores",TR("cat_instaladores_ext")],["videos",TR("videos")]]){
    const o=document.createElement("option"); o.value=v; o.textContent=txt; selCat.appendChild(o);
  }
  selCat.value=PESADOS.categoria;
  selCat.addEventListener("change",()=>{PESADOS.categoria=selCat.value;});
  const btn=document.createElement("button"); btn.id="btnPesados"; btn.className="btn primario"; btn.textContent=TR("buscar");
  btn.addEventListener("click",()=>lanzarPesados(btn));
  fila.appendChild(lbl1); fila.appendChild(inp); fila.appendChild(lbl2); fila.appendChild(sel);
  fila.appendChild(inpC); fila.appendChild(lbl3); fila.appendChild(selCat); fila.appendChild(btn);
  const res=document.createElement("div"); res.id="pesadosResultado";
  t.appendChild(fila); t.appendChild(res);
  cont.appendChild(t);
  renderPesadosResultado();
}
async function lanzarPesados(btn){
  if(btn){btn.disabled=true;btn.textContent=TR("lanzando");}
  let minBytes;
  if(PESADOS.minMB==="custom"){
    const mb=Number(PESADOS.custom);
    if(!isFinite(mb)||mb<=0){
      PESADOS.estado={running:false,resultado:null,raiz:PESADOS.ruta,
        error:TR("indica_un_tamano_minimo_personalizado_valido_mb"),
        sugerida:(PESADOS.estado&&PESADOS.estado.sugerida)||""};
      if(btn){btn.disabled=false;btn.textContent=TR("buscar");}
      renderPesadosResultado();
      return;
    }
    minBytes=Math.round(mb*1024*1024);
  }else{
    minBytes=Number(PESADOS.minMB)*1024*1024;
  }
  if(!PESADOS.ruta)PESADOS.ruta=(PESADOS.estado&&PESADOS.estado.sugerida)||"";
  if(!PESADOS.ruta){
    PESADOS.estado={running:false,resultado:null,error:TR("falta_la_carpeta_a_buscar"),sugerida:(PESADOS.estado&&PESADOS.estado.sugerida)||""};
    if(btn){btn.disabled=false;btn.textContent=TR("buscar");}
    renderPesadosResultado();
    return;
  }
  try{
    await api("/api/almacenamiento/pesados",{ruta:PESADOS.ruta,min_bytes:minBytes,categoria:PESADOS.categoria});
    detenerPollPesados();
    PESADOS.estado={running:true,raiz:PESADOS.ruta,archivos:0,bytes:0,
      resultado:null,min_bytes:minBytes,categoria:PESADOS.categoria,
      sugerida:(PESADOS.estado&&PESADOS.estado.sugerida)||""};
    renderPesadosResultado();
    iniciarPollPesados();
  }catch(err){
    PESADOS.estado={running:false,resultado:null,raiz:PESADOS.ruta,
      error:String(err&&err.message?err.message:err),
      sugerida:(PESADOS.estado&&PESADOS.estado.sugerida)||""};
    renderPesadosResultado();
  }finally{ if(btn){btn.disabled=false;btn.textContent=TR("buscar");} }
}
function iniciarPollPesados(){
  if(PESADOS.timer)return;
  PESADOS.timer=setInterval(tickPesados,1000);
}
function detenerPollPesados(){
  if(PESADOS.timer){clearInterval(PESADOS.timer);PESADOS.timer=null;}
}
async function tickPesados(){
  try{
    const r=await apiGet("/api/almacenamiento/pesados");
    PESADOS.estado=r;
    if(!r.running)detenerPollPesados();
  }catch(err){
    detenerPollPesados();
    if(PESADOS.estado)PESADOS.estado={...PESADOS.estado,running:false,
      error:String(err&&err.message?err.message:err)};
  }
  if(TAB==="carpetas")renderPesadosResultado();
}
function renderPesadosResultado(){
  const cont=$("pesadosResultado"); if(!cont)return;
  cont.innerHTML="";
  const est=PESADOS.estado;
  if(!est){
    const p=document.createElement("div"); p.className="alm-resumen";
    p.textContent=TR("elige_una_carpeta_un_tamano_minimo_y_una_categor");
    cont.appendChild(p); return;
  }
  if(est.running){
    const p=document.createElement("div"); p.className="alm-progreso";
    p.textContent=TR("buscando")+" "+fmtNum(est.archivos||0)+TR("archivos_analizados")+fmtBytes(est.bytes||0)+(est.actual?" \u2014 "+est.actual:"");
    cont.appendChild(p); return;
  }
  if(est.error){
    const p=document.createElement("div"); p.className="alm-error";
    p.textContent=TR("k")+est.error; cont.appendChild(p); return;
  }
  const res=est.resultado||[];
  const resumen=document.createElement("div"); resumen.className="alm-resumen";
  const minTxt=est.min_bytes?fmtBytes(est.min_bytes):"";
  resumen.textContent=(res.length?fmtNum(res.length)+TRP("archivo_s",res.length)+minTxt+TR("en_ruta")+fmtRuta(RAIZ_TXT(est.raiz)):TR("no_se_encontraron_archivos_con_esos_filtros_en")+fmtRuta(RAIZ_TXT(est.raiz)))+(est.transcurrida_s!=null?TR("analisis_en")+est.transcurrida_s+" s":"");
  cont.appendChild(resumen);
  const MAX_FILAS=100;
  for(const f of res.slice(0,MAX_FILAS)){
    cont.appendChild(filaExpandible(almNombreArchivo(f.ruta),almNombreCarpeta(f.ruta)+" \u00b7 "+(f.ext||""),f.bytes,f.ruta,null));
  }
  if(res.length>MAX_FILAS){
    const p=document.createElement("div"); p.className="alm-resumen";
    p.textContent=TR("se_muestran_los")+MAX_FILAS+TR("mas_pesados_de")+fmtNum(res.length)+".";
    cont.appendChild(p);
  }
}

// ---- Detector de duplicados por carpeta -------------------------------------
function renderDupsCard(cont){
  const t=tarjeta(TR("buscar_duplicados_en_carpeta"),TR("deteccion_en_3_fases_tamano_exacto_hash_parcial"));
  const fila=document.createElement("div"); fila.className="barra-seleccion alm-ctrl";
  const lbl=document.createElement("label"); lbl.className="alm-lbl"; lbl.textContent=TR("carpeta"); lbl.htmlFor="dupsRuta";
  const inp=document.createElement("input"); inp.id="dupsRuta"; inp.type="text"; inp.className="alm-input";
  const sugerida=(DUPS.estado&&DUPS.estado.sugerida)||"";
  inp.placeholder=sugerida||"C:\\Users\\...\\Downloads";
  inp.value=DUPS.ruta;
  inp.addEventListener("input",()=>{DUPS.ruta=inp.value.trim();});
  const btn=document.createElement("button"); btn.id="btnDups"; btn.className="btn primario"; btn.textContent=TR("buscar_duplicados");
  btn.addEventListener("click",()=>lanzarDups(btn));
  fila.appendChild(lbl); fila.appendChild(inp); fila.appendChild(btn);
  const nota=document.createElement("div"); nota.className="winsxs-nota";
  nota.textContent=TR("se_bloquean_las_rutas_criticas_del_sistema_windo");
  const res=document.createElement("div"); res.id="dupsResultado";
  t.appendChild(fila); t.appendChild(nota); t.appendChild(res);
  cont.appendChild(t);
  renderDupsResultado();
}
async function lanzarDups(btn){
  if(btn){btn.disabled=true;btn.textContent=TR("analizando");}
  if(!DUPS.ruta)DUPS.ruta=(DUPS.estado&&DUPS.estado.sugerida)||"";
  if(!DUPS.ruta){
    DUPS.msg=TR("falta_la_carpeta_a_analizar");
    if(btn){btn.disabled=false;btn.textContent=TR("buscar_duplicados");}
    renderDupsResultado(); return;
  }
  DUPS.sel.clear(); DUPS.msg=null;
  try{
    const r=await api("/api/almacenamiento/duplicados",{ruta:DUPS.ruta});
    detenerPollDups();
    DUPS.estado={running:true,ruta:r.ruta,scan_id:r.scan_id,grupos:null,
      archivos:0,bytes:0,sugerida:(DUPS.estado&&DUPS.estado.sugerida)||""};
    renderDupsResultado();
    iniciarPollDups();
  }catch(err){
    DUPS.estado={running:false,grupos:null,scan_id:null,ruta:DUPS.ruta,
      error:String(err&&err.message?err.message:err),
      sugerida:(DUPS.estado&&DUPS.estado.sugerida)||""};
    renderDupsResultado();
  }finally{ if(btn){btn.disabled=false;btn.textContent=TR("buscar_duplicados");} }
}
function iniciarPollDups(){
  if(DUPS.timer)return;
  DUPS.timer=setInterval(tickDups,1000);
}
function detenerPollDups(){
  if(DUPS.timer){clearInterval(DUPS.timer);DUPS.timer=null;}
}
async function tickDups(){
  try{
    const r=await apiGet("/api/almacenamiento/duplicados");
    DUPS.estado=r;
    if(!r.running)detenerPollDups();
  }catch(err){
    detenerPollDups();
    if(DUPS.estado)DUPS.estado={...DUPS.estado,running:false,
      error:String(err&&err.message?err.message:err)};
  }
  if(TAB==="carpetas")renderDupsResultado();
}
function dupsSelEnGrupo(grupo){
  let n=0;
  for(const f of grupo.lista||[])if(DUPS.sel.has(f.ruta))n++;
  return n;
}
function renderDupsResultado(){
  const cont=$("dupsResultado"); if(!cont)return;
  cont.innerHTML="";
  const est=DUPS.estado;
  if(DUPS.msg){
    const m=document.createElement("div");
    m.className="sistema-estado"+(DUPS.msg.charAt(0)==="\u26a0"?" error":"");
    m.textContent=DUPS.msg; cont.appendChild(m);
  }
  if(!est){
    const p=document.createElement("div"); p.className="alm-resumen";
    p.textContent=TR("elige_una_carpeta_por_defecto_descargas_y_pulsa");
    cont.appendChild(p); return;
  }
  if(est.running){
    const p=document.createElement("div"); p.className="alm-progreso";
    p.textContent=TR("analizando")+" "+fmtNum(est.archivos||0)+TR("archivos_2")+fmtBytes(est.bytes||0)+(est.actual?" \u2014 "+est.actual:"");
    cont.appendChild(p); return;
  }
  if(est.error){
    const p=document.createElement("div"); p.className="alm-error";
    p.textContent=TR("k")+est.error; cont.appendChild(p); return;
  }
  const grupos=est.grupos||[];
  if(!grupos.length){
    const p=document.createElement("div"); p.className="alm-resumen";
    p.textContent=TR("no_se_encontraron_duplicados_en")+fmtRuta(est.ruta||"")+" ("+fmtNum(est.archivos||0)+TR("archivos_analizados_2")+(est.transcurrida_s!=null?", "+est.transcurrida_s+" s":"")+")";
    cont.appendChild(p); return;
  }
  const resumen=document.createElement("div"); resumen.className="alm-resumen";
  resumen.textContent=fmtNum(grupos.length)+plural(" grupo(s) de duplicados \u00b7 recuperable ",grupos.length)+fmtBytes(est.ahorro_bytes||0)+TR("carpeta_3")+fmtRuta(est.ruta||"");
  cont.appendChild(resumen);
  const MAX_GRUPOS=50;
  grupos.slice(0,MAX_GRUPOS).forEach((g,gi)=>{
    const caja=document.createElement("div"); caja.className="dups-grupo";
    const cab=document.createElement("div"); cab.className="dups-cab";
    const info=document.createElement("div"); info.className="dups-info";
    const tit=document.createElement("div"); tit.className="dups-titulo";
    tit.textContent=fmtNum(g.archivos)+TR("archivos_identicos")+fmtBytes(g.bytes)+TR("cada_uno");
    const sub=document.createElement("div"); sub.className="dups-sub";
    sub.textContent="Recuperable: "+fmtBytes(g.ahorro_bytes||0)+" \u00b7 modificados: "+almFmtFecha(g.fecha);
    info.appendChild(tit); info.appendChild(sub);
    const btnG=document.createElement("button"); btnG.className="btn btn-mini";
    const total=(g.lista||[]).length;
    const actualizarBtn=()=>{
      const sel=dupsSelEnGrupo(g);
      btnG.disabled=sel===0||sel>=total;
      btnG.textContent=sel>=total?TR("conserva_al_menos_una_copia"):(TR("enviar")+sel+TR("a_la_papelera"));
      btnG.title=sel>=total?TR("para_enviar_copias_debes_dejar_siempre_al_menos"):"";
    };
    btnG.addEventListener("click",()=>enviarDupsGrupo(g,btnG));
    cab.appendChild(info); cab.appendChild(btnG);
    caja.appendChild(cab);
    for(const f of g.lista||[]){
      const filaA=document.createElement("div"); filaA.className="dups-archivo";
      const chk=document.createElement("input"); chk.type="checkbox"; chk.className="chk-seguro";
      chk.checked=DUPS.sel.has(f.ruta);
      const inf=document.createElement("div"); inf.className="dups-arch-info";
      const nom=document.createElement("div"); nom.className="dups-arch-nom"; nom.textContent=f.nombre;
      const sb=document.createElement("div"); sb.className="dups-arch-sub";
      sb.textContent=fmtRuta(almNombreCarpeta(f.ruta))+" \u00b7 "+almFmtFecha(f.fecha_mod);
      inf.appendChild(nom); inf.appendChild(sb);
      const tam=document.createElement("div"); tam.className="dups-arch-tam"; tam.textContent=fmtBytes(g.bytes);
      chk.addEventListener("change",()=>{
        if(chk.checked)DUPS.sel.add(f.ruta); else DUPS.sel.delete(f.ruta);
        actualizarBtn();
      });
      filaA.appendChild(chk); filaA.appendChild(inf); filaA.appendChild(tam);
      caja.appendChild(filaA);
    }
    actualizarBtn();
    cont.appendChild(caja);
  });
  if(grupos.length>MAX_GRUPOS){
    const p=document.createElement("div"); p.className="alm-resumen";
    p.textContent=TR("se_muestran_los")+MAX_GRUPOS+TR("grupos_con_mayor_espacio_recuperable");
    cont.appendChild(p);
  }
}
async function enviarDupsGrupo(g,btn){
  const scanId=DUPS.estado&&DUPS.estado.scan_id;
  if(!scanId)return;
  const total=(g.lista||[]).length;
  const rutas=(g.lista||[]).filter(f=>DUPS.sel.has(f.ruta)).map(f=>f.ruta);
  // Guardia de seguridad (el backend la vuelve a comprobar): nunca todas las copias.
  if(!rutas.length||rutas.length>=total)return;
  if(!window.confirm(TR("se_enviaran")+rutas.length+TRP("archivo_s_a_la_papelera_de_reciclaje_quedan_recu",rutas.length)+(total-rutas.length)+TRP("copia_s_en_su_carpeta_original_continuar",rutas.length)))return;
  btn.disabled=true; const txt=btn.textContent; btn.textContent=TR("enviando");
  try{
    const r=await api("/api/almacenamiento/duplicados/papelera",{scan_id:scanId,rutas});
    DUPS.msg="\u2713 "+(r.movidas||0)+TRP("archivo_s_enviados_a_la_papelera",r.movidas||0)+fmtBytes(r.liberado_bytes||0)+TR("recuperables_vuelve_a_buscar_para_actualizar_los");
    DUPS.estado={running:false,grupos:null,scan_id:null,ruta:(DUPS.estado&&DUPS.estado.ruta)||"",
      ahorro_bytes:0,sugerida:(DUPS.estado&&DUPS.estado.sugerida)||""};
    DUPS.sel.clear();
  }catch(err){
    DUPS.msg=TR("k")+(err&&err.message?err.message:String(err));
    btn.disabled=false; btn.textContent=txt;
  }
  renderDupsResultado();
}

// ---- Restos tras desinstalar (pestaña «Aplicaciones y juegos») --------------
async function buscarRestos(nombre){
  RESTOS.nombre=nombre; RESTOS.cargando=true; RESTOS.items=null;
  RESTOS.sel.clear(); RESTOS.msg=null;
  renderTabs();
  try{
    const r=await api("/api/apps/restos",{nombre});
    RESTOS.items=r.restos||[];
  }catch(err){
    RESTOS.items=[];
    RESTOS.msg=TR("error")+(err&&err.message?err.message:String(err));
  }
  RESTOS.cargando=false;
  renderTabs();
}
function renderRestosCard(cont){
  if(!RESTOS.nombre)return;
  const t=tarjeta(TR("restos_de")+RESTOS.nombre+TR("quote_close"),TR("carpetas_que_coinciden_con_esta_aplicacion_en_ap"));
  if(RESTOS.cargando){
    const p=document.createElement("div"); p.className="subtitulo";
    p.textContent=TR("buscando_restos"); t.appendChild(p);
    cont.appendChild(t); return;
  }
  if(RESTOS.msg){
    const m=document.createElement("div");
    m.className="sistema-estado"+(RESTOS.msg.charAt(0)==="\u26a0"?" error":"");
    m.textContent=RESTOS.msg; t.appendChild(m);
  }
  const items=RESTOS.items||[];
  if(!items.length){
    const p=document.createElement("div"); p.className="subtitulo";
    p.textContent=TR("no_se_encontraron_carpetas_de_restos_para_esta_a");
    t.appendChild(p); cont.appendChild(t); return;
  }
  const totalBytes=items.reduce((a,i)=>a+(i.bytes||0),0);
  const resumen=document.createElement("div"); resumen.className="alm-resumen";
  resumen.textContent=fmtNum(items.length)+TRP("carpeta_s",items.length)+fmtBytes(totalBytes)+" estimados";
  t.appendChild(resumen);
  for(const it of items){
    const filaR=document.createElement("div"); filaR.className="restos-fila";
    const chk=document.createElement("input"); chk.type="checkbox"; chk.className="chk-seguro";
    chk.checked=RESTOS.sel.has(it.ruta);
    const inf=document.createElement("div"); inf.className="restos-info";
    const nom=document.createElement("div"); nom.className="restos-nom"; nom.textContent=it.nombre||almNombreArchivo(it.ruta);
    const sb=document.createElement("div"); sb.className="restos-sub"; sb.textContent=fmtRuta(it.ruta)+" \u00b7 "+fmtNum(it.archivos||0)+TRP("archivo_s_2",it.archivos||0);
    inf.appendChild(nom); inf.appendChild(sb);
    const tam=document.createElement("div"); tam.className="restos-tam"; tam.textContent=fmtBytes(it.bytes||0);
    chk.addEventListener("change",()=>{
      if(chk.checked)RESTOS.sel.add(it.ruta); else RESTOS.sel.delete(it.ruta);
      actualizarBtn();
    });
    filaR.appendChild(chk); filaR.appendChild(inf); filaR.appendChild(tam);
    t.appendChild(filaR);
  }
  const pie=document.createElement("div"); pie.className="barra-seleccion";
  const btnE=document.createElement("button"); btnE.className="btn primario";
  const actualizarBtn=()=>{
    const n=RESTOS.sel.size;
    btnE.disabled=!n;
    btnE.textContent=n?(TR("enviar")+n+TR("a_la_papelera")):TR("enviar_a_la_papelera");
  };
  btnE.addEventListener("click",async()=>{
    const rutas=[...RESTOS.sel];
    if(!rutas.length)return;
    if(!window.confirm(TR("se_enviaran")+rutas.length+TRP("carpeta_s_de_restos_a_la_papelera_de_reciclaje_q",rutas.length)))return;
    btnE.disabled=true; btnE.textContent=TR("enviando");
    try{
      const r=await api("/api/almacenamiento/papelera",{rutas});
      RESTOS.msg="\u2713 "+(r.movidas||0)+TRP("elemento_s_enviados_a_la_papelera",r.movidas||0)+fmtBytes(r.liberado_bytes||0)+") \u2014 recuperables.";
      RESTOS.items=[]; RESTOS.sel.clear();
    }catch(err){
      RESTOS.msg=TR("k")+(err&&err.message?err.message:String(err));
    }
    renderTabs();
  });
  pie.appendChild(btnE); t.appendChild(pie);
  actualizarBtn();
  cont.appendChild(t);
}
// Carga inicial (una vez) del estado de pesados/duplicados: rutas sugeridas y
// reanudar el sondeo si quedara alg\u00fan an\u00e1lisis en curso al recargar la p\u00e1gina.
function cargarEstadosAlm(){
  if(!PESADOS.estado&&!PESADOS.timer){
    apiGet("/api/almacenamiento/pesados").then(r=>{
      PESADOS.estado=r;
      if(r.running)iniciarPollPesados();
      if(TAB==="carpetas")renderPesadosResultado();
    }).catch(()=>{});
  }
  if(!DUPS.estado&&!DUPS.timer){
    apiGet("/api/almacenamiento/duplicados").then(r=>{
      DUPS.estado=r;
      if(r.running)iniciarPollDups();
      if(TAB==="carpetas")renderDupsResultado();
    }).catch(()=>{});
  }
}

async function ejecutarLimpieza(indices,alFinalizar){
  // Función global: la usan tanto los botones «Limpiar este» como el botón
  // de confirmación del modal, cuyo manejador vive en el ámbito superior.
  const recs=(RES&&RES.recomendaciones)||[];
  // Descartar cualquier índice desactivado (requiere_admin) que haya llegado
  // a SEL por cualquier motivo, antes de enviar la petición.
  const desactivados=new Set(recs.filter(r=>r.requiere_admin).map(r=>r.indice));
  indices=indices.filter(i=>!desactivados.has(i));
  if(!indices.length){
    AVISO_RESULTADO=TR("no_hay_elementos_seleccionables_para_limpiar");
    renderTabs();
    return null;
  }
  const scanId=(RES&&RES.seguro_scan_id)||"";
  try{
    const r2=await api("/api/clean",{scan_id:scanId,indices});
    if(r2.ok){
      for(const i of indices)LIMPIADO.add(i);
      const partes=[(r2.dry_run?TR("simulacion"):TR("limpieza"))+": "+fmtBytes(r2.liberado_bytes)+TR("liberados_sep")+fmtNum(r2.archivos_borrados)+TR("archivos_borrados")];
      if(r2.omitidos_permisos)partes.push(fmtNum(r2.omitidos_permisos)+TR("omitidos_por_permisos"));
      if(r2.omitidos_en_uso)partes.push(fmtNum(r2.omitidos_en_uso)+TR("omitidos_por_estar_en_uso"));
      AVISO_RESULTADO=partes.join(" ·")+TR("detalle_log");
      alFinalizar&&alFinalizar(r2); renderTabs();
      return r2;
    }
    throw new Error(r2.error||TR("val_desconocido"));
  }catch(err){
    AVISO_RESULTADO=TR("error_al_limpiar")+(err&&err.message?err.message:String(err));
    renderTabs();
    return null;
  }
}
// ---- Limpieza (v1.2): subcategorías del agrupado SEGURO ---------------------
// Orden de aparición y etiquetas de los grupos visuales (Sistema /
// Navegadores / Shaders GPU / Desarrollo). Una subcategoría desconocida
// caería al final con su clave tal cual (no debería ocurrir).
const SUBCATS=[["sistema","Sistema"],["navegadores","Navegadores"],["gpu","Shaders GPU"],["desarrollo","Desarrollo"]];
const SUBCAT_KEYS={sistema:"sub_sistema",navegadores:"sub_navegadores",gpu:"sub_gpu",desarrollo:"sub_desarrollo"};
function SUBCAT_TXT(clave,etiqueta){const k=SUBCAT_KEYS[clave];return k?TR(k):etiqueta;}
// v2.0.x i18n: nombres del catálogo cerrado de recomendaciones de limpieza
// (generados por el backend con nombres fijos). Se mapean por nombre EXACTO;
// los patrones «Caché <App> (<detalle>)» se traducen con plantilla. Cualquier
// otro nombre (archivos/apps reales del usuario, p. ej. .gguf, pagefile.sys)
// pasa tal cual: son datos, no UI.
const LIMPIEZA_NOM_KEYS={
  "Papelera de reciclaje (todos los volúmenes)":"lim_papelera_todos",
  "Archivos temporales del usuario":"lim_temp_usuario",
  "Archivos temporales del sistema":"lim_temp_sistema",
  "Caché de Windows Update":"lim_cache_wu",
  "Volcados de fallos (CrashDumps)":"lim_crashdumps",
  "Volcados de memoria (Minidump)":"lim_minidumps",
  "Caché de pip":"lim_cache_pip",
  "Caché de npm (Local)":"lim_cache_npm_local",
  "Caché de npm (Roaming)":"lim_cache_npm_roaming",
  "Caché de pnpm":"lim_cache_pnpm",
  "Caché de uv":"lim_cache_uv",
  "Caché de NuGet (v3)":"lim_cache_nuget_v3",
  "Caché de NuGet (clásica)":"lim_cache_nuget_clasica",
  "Caché de Yarn":"lim_cache_yarn",
  "Caché de PyInstaller":"lim_cache_pyinstaller",
  "Caché de Gradle":"lim_cache_gradle"
};
function LIMPIEZA_NOM_TXT(n){
  const s=String(n||"");
  const k=LIMPIEZA_NOM_KEYS[s];
  if(k)return TR(k);
  const m=/^Caché (.+?) \((.*)\)$/.exec(s);
  if(m)return t("lim_cache_pat",{app:m[1],det:m[2]});
  return s;
}
// v2.0.x i18n: tipos de componente del escaneo (catálogo cerrado del backend:
// «Juego Steam», «Instalación», «ProgramData»). Se traducen SOLO al pintar.
const APP_TIPO_KEYS={"Juego Steam":"app_tipo_juego_steam","Instalación":"app_tipo_instalacion"};
function APP_TIPO_TXT(v){const k=APP_TIPO_KEYS[v];return k?TR(k):v;}
// v2.0.x i18n: nombres del catálogo cerrado de apps recomendadas que llevan
// anotación en español («Python (última versión)»). Los IDs winget y el resto
// de nombres (nombres de producto) no se tocan.
const RECAPP_NOM_KEYS={"Python (última versión)":"recapp_python_ultima"};
function RECAPP_NOM_TXT(n){const k=RECAPP_NOM_KEYS[n];return k?TR(k):n;}
function renderLimpieza(res){
  // Tarjeta de limpieza profunda (WinSxS) siempre visible, independientemente
  // de que haya recomendaciones de cachés o no.
  $("contenido").appendChild(renderWinsxsCard());
  const recs=res.recomendaciones||[];
  const seguro=recs.filter(r=>r.nivel==="VACIAR"&&!LIMPIADO.has(r.indice));
  const cuidado=recs.filter(r=>r.nivel==="CUIDADO"&&!LIMPIADO.has(r.indice));
  if(!seguro.length&&!cuidado.length){
    const t=tarjeta(TR("recomendaciones"),TR("nada_que_limpiar_de_momento_o_todo_ya_ha_sido_li"));
    $("contenido").appendChild(t);
    renderIaCard(); return;
  }
  function actualizarBarra(){
    // Los ítems desactivados (requiere_admin sin privilegios) no se cuentan
    // ni en el número de seleccionados ni en el total estimado.
    const sel=seguro.filter(r=>SEL.has(r.indice)&&!r.requiere_admin);
    const bytesSel=sel.reduce((a,r)=>a+r.bytes,0);
    const info=$("selInfo"); if(info)info.textContent=fmtNum(sel.length)+TRP("seleccionado_s",sel.length)+fmtBytes(bytesSel);
    const btn=$("btnVaciarSel");
    if(btn){btn.disabled=!sel.length;btn.textContent=sel.length?TR("vaciar_seleccionados")+fmtBytes(bytesSel)+")":TR("vaciar_seleccionados_2");}
    const todo=$("chkTodo");
    const seleccionables=seguro.filter(r=>!r.proceso_abierto&&!r.requiere_admin);
    if(todo)todo.checked=seleccionables.length>0&&seleccionables.every(r=>SEL.has(r.indice));
  }
  function abrirModal(){
    AVISO=seguro.filter(r=>SEL.has(r.indice)&&!r.requiere_admin);
    const bytes=AVISO.reduce((a,r)=>a+r.bytes,0);
    $("modalResumen").textContent=TR("se_vaciaran")+fmtNum(AVISO.length)+TRP("elemento_s_por_un_total_estimado_de",AVISO.length)+fmtBytes(bytes)+" ("+fmtNum(bytes)+" bytes exactos): "+AVISO.map(r=>LIMPIEZA_NOM_TXT(r.nombre)).join(", ")+".";
    const hayPapelera=AVISO.some(r=>/papelera/i.test(r.nombre)||/\$Recycle/i.test(String(r.ruta||"")));
    $("modalAviso").classList.toggle("oculto",!hayPapelera);
    $("modalFondo").classList.remove("oculto");
  }
  const t=tarjeta(TR("recomendaciones"),TR("que_puedes_vaciar_con_seguridad_y_que_conviene_r"));
  const avisoLimpieza=document.createElement("div"); avisoLimpieza.id="avisoLimpieza"; avisoLimpieza.className="aviso-limpieza oculto";
  if(AVISO_RESULTADO){avisoLimpieza.textContent=AVISO_RESULTADO;avisoLimpieza.classList.remove("oculto");}
  t.appendChild(avisoLimpieza);
  if(seguro.length){
    const cab=document.createElement("div"); cab.className="rec-titulo";
    const badge=document.createElement("span"); badge.className="badge vaciar"; badge.textContent=TR("seguro");
    cab.appendChild(badge); cab.appendChild(document.createTextNode(TR("vaciar_con_casillas_de_verificacion")));
    t.appendChild(cab);
    const barraSel=document.createElement("div"); barraSel.className="barra-seleccion";
    const lbl=document.createElement("label"); lbl.className="sel-todo";
    const chkTodo=document.createElement("input"); chkTodo.type="checkbox"; chkTodo.id="chkTodo";
    chkTodo.addEventListener("change",()=>{ SEL.clear(); if(chkTodo.checked)for(const r of seguro)if(!r.proceso_abierto&&!r.requiere_admin)SEL.add(r.indice); document.querySelectorAll(".chk-seguro").forEach(c=>{c.checked=chkTodo.checked&&c.dataset.procesoAbierto!=="1"&&c.dataset.requiereAdmin!=="1";}); actualizarBarra(); });
    lbl.appendChild(chkTodo); lbl.appendChild(document.createTextNode(TR("seleccionar_todo"))); barraSel.appendChild(lbl);
    const info=document.createElement("span"); info.className="subtitulo"; info.id="selInfo"; barraSel.appendChild(info);
    t.appendChild(barraSel);
    // v1.2: agrupado visual por subcategoría con subtítulo compacto y
    // conteo/tamaño por grupo. Las casillas, los badges de proceso en
    // ejecución y el botón «Limpiar este» se conservan tal cual.
    const grupos=new Map();
    for(const r of seguro){
      const k=r.subcategoria||"sistema";
      if(!grupos.has(k))grupos.set(k,[]);
      grupos.get(k).push(r);
    }
    const orden=SUBCATS.filter(([k])=>grupos.has(k))
      .concat([...grupos.keys()].filter(k=>!SUBCATS.some(([s])=>s===k)).map(k=>[k,k]));
    for(const [clave,etiqueta] of orden){
      const items=grupos.get(clave);
      const bytesG=items.reduce((a,r)=>a+r.bytes,0);
      const cabg=document.createElement("div");
      cabg.className="subcat-titulo"; cabg.dataset.subcategoria=clave;
      cabg.textContent=SUBCAT_TXT(clave,etiqueta)+" ("+items.length+") \u00b7 "+fmtBytes(bytesG);
      t.appendChild(cabg);
      for(const r of items){
        const f=filaExpandible(LIMPIEZA_NOM_TXT(r.nombre),r.ruta||TR("papelera_del_sistema"),r.bytes,r.ruta||"",null);
        const chk=document.createElement("input"); chk.type="checkbox"; chk.className="chk-seguro";
        chk.checked=SEL.has(r.indice);
        if(r.requiere_admin)chk.disabled=true;
        if(r.proceso_abierto)chk.dataset.procesoAbierto="1";
        if(r.requiere_admin)chk.dataset.requiereAdmin="1";
        chk.addEventListener("change",()=>{ if(chk.checked)SEL.add(r.indice);else SEL.delete(r.indice); actualizarBarra(); });
        // Columna fija a la izquierda (antes del título): el badge de aviso de
        // proceso, que va a la derecha junto al tamaño, no desplaza el checkbox.
        f.querySelector(".fila-cab").insertBefore(Object.assign(document.createElement("span"),{className:"chk-contenedor"}),f.querySelector(".fila-info"));
        f.querySelector(".chk-contenedor").appendChild(chk);
        if(r.proceso_abierto&&r.proceso){
          const av=document.createElement("span"); av.className="aviso-proceso";
          av.textContent=TR("k")+r.proceso+TR("en_ejecucion_cierralo_antes_de_limpiar");
          av.title=TR("la_app_debe_cerrarse_antes_de_limpiar_su_cache_s");
          f.querySelector(".fila-cab").insertBefore(av,f.querySelector(".fila-tam"));
        }
        const panel=f.querySelector(".panel");
        if(r.requiere_admin){
          const bm=document.createElement("span"); bm.className="badge admin admin-badge"; bm.textContent=TR("requiere_administrador");
          bm.title=TR("se_necesita_ejecutar_la_app_como_administrador_p");
          f.querySelector(".fila-cab").insertBefore(bm,f.querySelector(".fila-tam"));
          const nota=document.createElement("span"); nota.className="subtitulo"; nota.style.margin="0 8px"; nota.textContent=TR("requiere_administrador_para_vaciarse");
          panel.appendChild(nota);
        }else{
          const bLimpiar=document.createElement("button"); bLimpiar.className="btn btn-mini"; bLimpiar.textContent=TR("limpiar_este");
          bLimpiar.addEventListener("click",()=>{ bLimpiar.disabled=true; bLimpiar.textContent=TR("limpiando"); ejecutarLimpieza([r.indice],(res2)=>{bLimpiar.remove();}); });
          panel.appendChild(bLimpiar);
        }
        t.appendChild(f);
      }
    }
    const pie=document.createElement("div"); pie.className="barra-seleccion";
    const btnVaciar=$("btnVaciarSel")||null; void btnVaciar;
    const bVS=document.createElement("button"); bVS.id="btnVaciarSel"; bVS.className="btn primario";
    bVS.addEventListener("click",abrirModal);
    pie.appendChild(bVS); t.appendChild(pie);
  }
  if(cuidado.length){
    const cab=document.createElement("div"); cab.className="rec-titulo";
    const badge=document.createElement("span"); badge.className="badge revisar"; badge.textContent=TR("cuidado");
    cab.appendChild(badge); cab.appendChild(document.createTextNode(TR("solo_informativa_no_se_borra_directamente_con_se")));
    t.appendChild(cab);
    for(const r of cuidado){
      const f=filaExpandible(LIMPIEZA_NOM_TXT(r.nombre),r.ruta||"",r.bytes,r.ruta||"",null);
      const panel=f.querySelector(".panel");
      if(r.no_borrar){
        const bs=document.createElement("span"); bs.className="badge sistema"; bs.textContent=TR("sistema_no_borrar");
        bs.title=TR("archivo_critico_de_windows_pagefile_hiberfil_swa");
        const nota=document.createElement("span"); nota.className="subtitulo"; nota.style.margin="0 8px";
        nota.textContent=TR("archivo_critico_de_windows_solo_informativo_no_s");
        f.querySelector(".fila-cab").insertBefore(bs,f.querySelector(".fila-tam"));
        panel.appendChild(nota);
      }else{
        const nota=document.createElement("span"); nota.className="subtitulo"; nota.style.margin="0 8px";
        nota.textContent=r.tipo==="archivo"?TR("se_borra_el_archivo_suelto"):TR("se_vacia_el_contenido_de_la_carpeta");
        const bLimpiar=document.createElement("button"); bLimpiar.className="btn btn-mini"; bLimpiar.textContent=TR("limpiar_este");
        bLimpiar.addEventListener("click",()=>{ bLimpiar.disabled=true; bLimpiar.textContent=TR("limpiando"); ejecutarLimpieza([r.indice],null); });
        panel.appendChild(nota); panel.appendChild(bLimpiar);
        if(r.proceso_abierto&&r.proceso){
          const av=document.createElement("span"); av.className="aviso-proceso";
          av.textContent=TR("k")+r.proceso+TR("en_ejecucion_cierralo_antes_de_limpiar");
          av.title=TR("la_app_debe_cerrarse_antes_de_limpiar_su_cache_s");
          panel.appendChild(av);
        }
      }
      t.appendChild(f);
    }
  }
  $("contenido").appendChild(t);
  actualizarBarra();
  renderIaCard();
  renderInstaladoresCard();
}
// ---- Auditor de modelos IA (.gguf / .safetensors) (v1.2) --------------------
// Estrictamente informativo: el análisis consulta GET
// /api/limpieza/auditor_ia y el envío a la Papelera de archivos concretos
// pasa por POST /api/limpieza/papelera_archivo (SHFileOperationW con
// FOF_ALLOWUNDO: todo queda recuperable; nunca hay borrado permanente).
const IA={estado:null,cargando:false,msg:null};
function renderIaCard(){
  const cont=$("contenido");
  const t=tarjeta(TR("auditor_de_modelos_ia_gguf_safetensors"),TR("ia_auditor_sub"));
  t.id="iaCard";
  const barra=document.createElement("div"); barra.className="barra-seleccion";
  const btn=document.createElement("button"); btn.className="btn primario"; btn.id="btnAnalizarIa";
  btn.textContent=IA.estado?TR("volver_a_analizar"):TR("analizar_modelos");
  btn.addEventListener("click",()=>analizarIa(btn));
  barra.appendChild(btn);
  const info=document.createElement("span"); info.className="subtitulo"; info.id="iaInfo"; info.style.marginBottom="0";
  barra.appendChild(info);
  t.appendChild(barra);
  const zona=document.createElement("div"); zona.id="iaResultado";
  t.appendChild(zona);
  cont.appendChild(t);
  renderIaResultado();
}
async function analizarIa(btn){
  if(IA.cargando)return;
  IA.cargando=true; btn.disabled=true; btn.textContent=TR("analizando");
  try{
    const r=await apiGet("/api/limpieza/auditor_ia",120000);
    IA.estado=(r&&r.ok!==false)?r:null;
    IA.msg=null;
  }catch(err){
    IA.estado=null;
    IA.msg=TR("error_al_analizar_los_modelos")+(err&&err.message?err.message:String(err));
  }finally{ IA.cargando=false; btn.disabled=false; btn.textContent=TR("volver_a_analizar"); }
  renderIaResultado();
}
// Sección de hallazgos del auditor: filas con nombre/detalle, tamaño y los
// dos botones seguros («Abrir ubicación» y «Enviar a Papelera» con
// confirmación explícita).
function iaSeccion(titulo,filas){
  const s=document.createElement("div"); s.className="ia-seccion"; s.dataset.seccion=titulo;
  const cab=document.createElement("div"); cab.className="rec-titulo"; cab.textContent=titulo;
  s.appendChild(cab);
  for(const f of filas){
    const fila=document.createElement("div"); fila.className="ia-fila";
    const info=document.createElement("div"); info.className="ia-fila-info";
    const nom=document.createElement("div"); nom.className="ia-fila-nom"; nom.textContent=f.nombre;
    const sub=document.createElement("div"); sub.className="ia-fila-sub"; sub.textContent=f.sub||"";
    info.appendChild(nom); info.appendChild(sub);
    const tam=document.createElement("div"); tam.className="ia-fila-tam"; tam.textContent=fmtBytes(f.bytes);
    const btnAbrir=document.createElement("button"); btnAbrir.className="btn btn-mini"; btnAbrir.textContent=TR("abrir_ubicacion");
    btnAbrir.addEventListener("click",()=>{ api("/api/open_location",{path:f.ruta}).catch(()=>{}); });
    const rutas=f.archivos&&f.archivos.length?f.archivos:[f.ruta];
    const btnPapelera=document.createElement("button"); btnPapelera.className="btn btn-mini"; btnPapelera.textContent=TR("enviar_a_papelera");
    btnPapelera.addEventListener("click",()=>iaEnviarPapelera(rutas,btnPapelera));
    fila.appendChild(info); fila.appendChild(tam); fila.appendChild(btnAbrir); fila.appendChild(btnPapelera);
    s.appendChild(fila);
  }
  return s;
}
function iaPad5(n){ return String(n).padStart(5,"0"); }
function renderIaResultado(){
  const zona=$("iaResultado"); if(!zona)return;
  zona.innerHTML="";
  const e=IA.estado;
  if(IA.msg){
    const m=document.createElement("div"); m.className="alm-error"; m.textContent=IA.msg;
    zona.appendChild(m);
  }
  if(!e){
    const v=document.createElement("div"); v.className="vacio"; v.style.padding="24px 10px";
    v.textContent=TR("aun_no_hay_analisis_pulsa_analizar_modelos_para");
    zona.appendChild(v);
    return;
  }
  const inc=e.incompletos||[],sh=e.shards_huerfanos||[],cu=e.cuantizaciones_multiples||[];
  const resumen=document.createElement("div"); resumen.className="alm-resumen";
  resumen.textContent=fmtNum(e.total_modelos||0)+TRP("modelo_s",e.total_modelos||0)+fmtBytes(e.tamano_total||0)+" \u00b7 "+inc.length+TRP("incompleto_s",inc.length)+sh.length+TRP("shard_s_huerfano_s",sh.length)+cu.length+TRP("grupo_s_con_cuantizaciones_multiples",cu.length);
  zona.appendChild(resumen);
  if(!inc.length&&!sh.length&&!cu.length){
    const ok=document.createElement("div"); ok.className="aviso-limpieza";
    ok.textContent=TR("sin_hallazgos_no_se_detectaron_descargas_incompl");
    zona.appendChild(ok);
    return;
  }
  if(inc.length){
    zona.appendChild(iaSeccion(TR("descargas_incompletas"),inc.map(f=>({
      nombre:f.nombre,sub:f.ruta,bytes:f.bytes,ruta:f.ruta}))));
  }
  if(sh.length){
    zona.appendChild(iaSeccion(TR("shards_huerfanos"),sh.map(g=>({
      nombre:g.modelo+TR("faltan_las_partes")+g.faltan.map(iaPad5).join(", ")+TR("of_sep")+iaPad5(g.total_partes),
      sub:g.carpeta,bytes:g.bytes,ruta:g.carpeta,archivos:g.archivos||[]}))));
  }
  if(cu.length){
    zona.appendChild(iaSeccion(TR("cuantizaciones_multiples_del_mismo_modelo"),cu.map(g=>({
      nombre:g.modelo,sub:TR("variantes_pfx")+g.variantes.join(", "),
      bytes:g.bytes,ruta:(g.archivos[0]||{}).ruta||"",
      archivos:(g.archivos||[]).map(a=>a.ruta)}))));
  }
}
async function iaEnviarPapelera(rutas,btn){
  if(!rutas||!rutas.length||!btn)return;
  const mensaje=TR("enviar_pfx")+rutas.length+TRP("archivo_s_a_la_papelera_de_reciclaje_quedaran_re",rutas.length);
  if(window.confirm&&!window.confirm(mensaje))return;
  btn.disabled=true; btn.textContent=TR("enviando");
  try{
    const r=await api("/api/limpieza/papelera_archivo",{rutas:rutas});
    if(r.ok){ IA.msg=TR("enviado_a_la_papelera")+fmtNum(r.movidas||0)+TRP("archivo_s_recuperables",r.movidas||0); }
    else throw new Error(r.error||TR("fallo_desconocido"));
  }catch(err){
    IA.msg=TR("error_al_enviar_a_la_papelera")+(err&&err.message?err.message:String(err));
  }
  renderIaResultado();
}
// ---- Instaladores olvidados en Descargas (v1.6.0) ---------------------------
// Categoría informativa/segura: .exe/.msi con más de 30 días en
// %USERPROFILE%\Downloads (GET /api/limpieza/instaladores_olvidados). El
// envío es SOLO a la Papelera vía POST /api/limpieza/papelera_archivo tras
// confirmación explícita (recuperable; nunca borrado permanente).
const INST_OLV={estado:null,cargando:false,msg:null};
function renderInstaladoresCard(){
  const cont=$("contenido");
  const t=tarjeta(TR("instaladores_olvidados_en_descargas"),TR("exe_msi_con_mas_de_30_dias_solo_informativo_envi"));
  t.id="instaladoresOlvidadosCard";
  const barra=document.createElement("div"); barra.className="barra-seleccion";
  const btn=document.createElement("button"); btn.className="btn primario"; btn.id="btnAnalizarInstaladores";
  btn.textContent=INST_OLV.estado?TR("volver_a_buscar"):TR("buscar_instaladores_antiguos");
  btn.addEventListener("click",()=>analizarInstaladores(btn));
  barra.appendChild(btn);
  const info=document.createElement("span"); info.className="subtitulo"; info.style.marginBottom="0";
  if(INST_OLV.estado){
    info.textContent=fmtNum(INST_OLV.estado.total||0)+TRP("archivos_punto",INST_OLV.estado.total||0)+fmtBytes(INST_OLV.estado.total_bytes||0);
  }
  barra.appendChild(info);
  t.appendChild(barra);
  const zona=document.createElement("div"); zona.id="instaladoresResultado";
  t.appendChild(zona);
  cont.appendChild(t);
  renderInstaladoresResultado();
}
async function analizarInstaladores(btn){
  if(INST_OLV.cargando)return;
  INST_OLV.cargando=true; btn.disabled=true; btn.textContent=TR("buscando");
  try{
    const r=await apiGet("/api/limpieza/instaladores_olvidados");
    INST_OLV.estado=(r&&r.ok!==false)?r:{items:[],total:0,total_bytes:0};
    INST_OLV.msg=null;
  }catch(err){
    INST_OLV.estado=null;
    INST_OLV.msg=TR("error_al_buscar_instaladores")+(err&&err.message?err.message:String(err));
  }finally{ INST_OLV.cargando=false; btn.disabled=false; btn.textContent=TR("volver_a_buscar"); }
  renderInstaladoresResultado();
}
function renderInstaladoresResultado(){
  const zona=$("instaladoresResultado"); if(!zona)return;
  zona.innerHTML="";
  if(INST_OLV.msg){
    const m=document.createElement("div"); m.className="alm-error"; m.textContent=INST_OLV.msg;
    zona.appendChild(m);
  }
  const e=INST_OLV.estado;
  if(!e){
    const v=document.createElement("div"); v.className="vacio"; v.style.padding="16px 10px";
    v.textContent=TR("aun_no_hay_busqueda_pulsa_buscar_instaladores_an");
    zona.appendChild(v);
    return;
  }
  const items=Array.isArray(e.items)?e.items:[];
  if(!items.length){
    const ok=document.createElement("div"); ok.className="aviso-limpieza";
    ok.textContent=TR("sin_hallazgos_no_hay_instaladores_antiguos_en_de");
    zona.appendChild(ok);
    return;
  }
  for(const it of items){
    const fila=document.createElement("div"); fila.className="ia-fila";
    const info=document.createElement("div"); info.className="ia-fila-info";
    const nom=document.createElement("div"); nom.className="ia-fila-nom"; nom.textContent=it.nombre;
    const sub=document.createElement("div"); sub.className="ia-fila-sub";
    sub.textContent=(it.ruta||"")+" \u2014 "+(it.dias!=null?it.dias+TR("dias"):TR("antiguedad"));
    info.appendChild(nom); info.appendChild(sub);
    const tam=document.createElement("div"); tam.className="ia-fila-tam"; tam.textContent=fmtBytes(it.bytes||0);
    const btnPapelera=document.createElement("button"); btnPapelera.className="btn btn-mini"; btnPapelera.textContent=TR("enviar_a_papelera");
    btnPapelera.addEventListener("click",()=>instaladoresEnviarPapelera([it.ruta],btnPapelera));
    fila.appendChild(info); fila.appendChild(tam); fila.appendChild(btnPapelera);
    zona.appendChild(fila);
  }
}
async function instaladoresEnviarPapelera(rutas,btn){
  if(!rutas||!rutas.length||!btn)return;
  const mensaje=TR("enviar_pfx")+rutas.length+TRP("instalador_es_antiguo_s_a_la_papelera_de_recicla",rutas.length);
  if(window.confirm&&!window.confirm(mensaje))return;
  btn.disabled=true; btn.textContent=TR("enviando");
  try{
    const r=await api("/api/limpieza/papelera_archivo",{rutas:rutas});
    if(r.ok){ INST_OLV.msg=TR("enviado_a_la_papelera")+fmtNum(r.movidas||0)+TRP("archivo_s_recuperables",r.movidas||0); }
    else throw new Error(r.error||TR("fallo_desconocido"));
  }catch(err){
    INST_OLV.msg=TR("error_al_enviar_a_la_papelera")+(err&&err.message?err.message:String(err));
  }
  INST_OLV.estado=null;   // la lista queda obsoleta tras el env\u00edo
  renderInstaladoresResultado();
}
// ---- Pestaña Red -----------------------------------------------------------
// Independiente del escaneo: se puede usar sin haber escaneado discos.
const RED={info:null,admin:false,cargando:false,benchmark:null,estabilidad:null,aviso:null,avisoAcciones:null,ocupado:false,
  // v1.6.0: señal Wi-Fi del adaptador activo (solo se muestra con conectado=true).
  wifi:null,wifiCargando:false,
  // v1.3.1: DNS personalizado del benchmark, puertos TCP por proceso, IP
  // pública y traza rápida (tracert). «filtroPuertos» arranca en «listen»
  // (Escuchando) para ir directo al grano; el resto de controles se
  // persisten entre re-renderizados igual que los de abajo.
  dnsPersonalizado:"",puertos:null,puertosCargando:false,filtroPuertos:"listen",busquedaPuertos:"",avisoPuertos:null,
  ip:null,ipCargando:false,avisoIp:null,hostTracert:"",tracert:null,tracertCargando:false,avisoTracert:null,
  // Controles persistidos: al re-renderizar (benchmark/estabilidad/acciones) los
  // <select>/<input> conservan el valor elegido por el usuario en vez de volver
  // a su valor por defecto.
  rondas:"3",host:"1.1.1.1",pings:"15"};
// Proveedores públicos ofrecidos en la columna «Acción» de la tabla DNS.
const DNS_PROVEEDORES=[
  {nombre:"Cloudflare",primario:"1.1.1.1",secundario:"1.0.0.1"},
  {nombre:"Google",primario:"8.8.8.8",secundario:"8.8.4.4"},
  {nombre:"Quad9",primario:"9.9.9.9",secundario:"149.112.112.112"},
  {nombre:"OpenDNS",primario:"208.67.222.222",secundario:"208.67.220.220"}
];
// Deshabilita/habilita todos los controles de la pestaña Red (benchmark,
// estabilidad y acciones) para evitar ejecuciones simultáneas.
function redBloquearUI(bloquear){
  RED.ocupado=!!bloquear;
  document.querySelectorAll("#contenido .btn, #contenido select, #contenido input").forEach(el=>{
    if(bloquear){ el.dataset.redPrevDisabled=el.disabled?"1":"0"; el.disabled=true; }
    else if(el.dataset.redPrevDisabled!==undefined){ el.disabled=el.dataset.redPrevDisabled==="1"; delete el.dataset.redPrevDisabled; }
  });
}
function renderRed(){
  const cont=$("contenido");
  // v1.4.1: sin tarjeta contenedora exterior. Cada sección se pinta como una
  // tarjeta independiente directamente en #contenido (mismo patrón que las
  // pestañas «Sistema», «Actualizaciones» y «Ajustes»).
  renderRedInfo(cont);
  renderRedWifi(cont);
  renderRedDns(cont);
  renderRedPuertos(cont);
  renderRedIpTracert(cont);
  renderRedAcciones(cont);
  renderRedEstabilidad(cont);
  // Carga automática de «Conexión actual» al abrir la pestaña (una sola vez por
  // sesión de pestaña: si ya hay datos no se repite la consulta). Lo mismo
  // aplica a «Puertos TCP» (v1.3.1): la tabla se rellena sola al entrar.
  if(!RED.info&&!RED.cargando)cargarRedInfo();
  if(!RED.wifi&&!RED.wifiCargando)cargarRedWifi();
  if(!RED.puertos&&!RED.puertosCargando)cargarRedPuertos();
}
// v1.6.0: tarjeta discreta de señal Wi-Fi. Solo se pinta cuando el adaptador
// está conectado (GET /api/red/wifi → {"conectado": true}); en PCs sin Wi-Fi
// o con la interfaz apagada no se añade nada a la pestaña.
async function cargarRedWifi(){
  if(RED.wifiCargando)return;
  RED.wifiCargando=true;
  try{
    const r=await apiGet("/api/red/wifi");
    RED.wifi=(r&&r.wifi&&typeof r.wifi==="object")?r.wifi:null;
  }catch(err){
    RED.wifi=null;
  }finally{
    RED.wifiCargando=false;
    if(TAB==="red")renderTabs();
  }
}
function renderRedWifi(cont){
  const w=RED.wifi;
  if(!w||!w.conectado)return;
  const t=tarjeta(TR("senal_wi_fi"),TR("adaptador_inalambrico_activo_netsh_wlan_show_int"));
  t.id="tarjetaRedWifi";
  const g=document.createElement("div"); g.className="metricas";
  const filas=[
    ["Red (SSID)",w.ssid||"—"],
    [TR("senal"),(w.senal_pct!=null?w.senal_pct+"%":"—")],
    [TR("red_banda"),w.banda||"—"],
    [TR("red_canal"),(w.canal!=null?String(w.canal):"—")],
    [TR("recepcion"),(w.velocidad_rx_mbps!=null?w.velocidad_rx_mbps+" Mbit/s":"—")],
    [TR("transmision"),(w.velocidad_tx_mbps!=null?w.velocidad_tx_mbps+" Mbit/s":"—")]];
  for(const [etiqueta,valor] of filas){
    const c=document.createElement("div"); c.className="metrica";
    const v=document.createElement("div"); v.className="valor"; v.textContent=valor;
    const e=document.createElement("div"); e.className="etiqueta"; e.textContent=etiqueta;
    c.appendChild(v); c.appendChild(e); g.appendChild(c);
  }
  t.appendChild(g);
  cont.appendChild(t);
}
function dnsOrigenTxt(v){
  if(v==="Estático")return TR("dns_origen_estatico");
  if(v==="Estático (manual)")return TR("dns_origen_estatico_manual");
  return v||"";
}
function renderRedInfo(cont){
  const t=tarjeta(TR("conexion_actual"),TR("red_info_sub"));
  const info=RED.info;
  const cab=document.createElement("div"); cab.className="red-cab-tarjeta";
  cab.appendChild(t.querySelector("h2"));
  const b=document.createElement("button"); b.className="btn btn-mini"; b.textContent=TR("actualizar");
  b.addEventListener("click",()=>cargarRedInfo());
  cab.appendChild(b);
  t.insertBefore(cab,t.firstChild);
  if(RED.cargando){
    const p=document.createElement("div"); p.className="subtitulo"; p.textContent=TR("consultando_el_adaptador_activo");
    t.appendChild(p);
  }else if(!info){
    const p=document.createElement("div"); p.className="subtitulo"; p.textContent=TR("sin_datos_del_adaptador");
    t.appendChild(p);
  }else if(info.error&&!info.ip){
    const p=document.createElement("div"); p.className="subtitulo"; p.textContent=TR("no_se_pudo_leer_la_configuracion")+info.error;
    t.appendChild(p);
  }else{
    const g=document.createElement("div"); g.className="metricas";
    const filas=[[TR("adaptador"),info.nombre||"—"],[TR("interfaz"),info.descripcion||"—"],[TR("direccion_ip"),info.ip||"—"],[TR("mascara_de_subred"),info.mascara||"—"],[TR("puerta_enlace"),info.gateway||"—"],[TR("servidores_dns"),(info.dns||[]).join(", ")||"—"],[TR("velocidad_del_enlace"),info.velocidad||"—"],info.dns_origen?[TR("origen_dns"),dnsOrigenTxt(info.dns_origen)]:[TR("estado"),info.estado||TR("conectado")]];
    for(const [etiqueta,valor] of filas){
      const c=document.createElement("div"); c.className="metrica";
      const v=document.createElement("div"); v.className="valor"; v.textContent=valor;
      const e=document.createElement("div"); e.className="etiqueta"; e.textContent=etiqueta;
      c.appendChild(v); c.appendChild(e); g.appendChild(c);
    }
    t.appendChild(g);
    if(!RED.admin){
      const nota=document.createElement("div"); nota.className="subtitulo"; nota.textContent=TR("sin_privilegios_de_administrador_las_acciones_qu");
      t.appendChild(nota);
    }
  }
  cont.appendChild(t);
}
async function cargarRedInfo(){
  RED.cargando=true; renderTabs();
  try{
    const r=await apiGet("/api/red/info");
    RED.info=r.info;
    // v2.0.x: el backend devuelve «admin» en la raíz Y dentro de info; se
    // lee con respaldo mutuo para que jamás se muestre el aviso de
    // privilegios estando DSTForge elevado (antes leía solo r.admin, que
    // el backend no incluía en la raíz → false siempre).
    RED.admin=(r.admin!=null)?!!r.admin:!!(r.info&&r.info.admin);
  }catch(err){
    RED.info={error:String(err&&err.message?err.message:err)};
  }finally{ RED.cargando=false; renderTabs(); }
}
// Lanza el benchmark de DNS: número de rondas del <select> y DNS
// personalizado opcional (v1.3.1, persiste en RED). Función separada del
// botón para poder probarla directamente (mismo patrón que el resto de
// acciones de la pestaña).
async function medirDns(sel){
  redBloquearUI(true);
  try{
    let url="/api/red/dns?rondas="+encodeURIComponent(sel.value);
    const pers=String(RED.dnsPersonalizado||"").trim();
    if(pers)url+="&dns_personalizado="+encodeURIComponent(pers);
    const r=await apiGet(url);
    RED.benchmark=r.benchmark;
  }catch(err){
    RED.benchmark=null; RED.aviso=TR("error_en_el_benchmark")+(err&&err.message?err.message:String(err));
  }finally{ redBloquearUI(false); }
  renderTabs();
}
function renderRedDns(cont){
  const t=tarjeta(TR("benchmark_de_dns"),TR("consulta_dns_real_udp_al_puerto_53_de_www_google"));
  const fila=document.createElement("div"); fila.className="barra-seleccion red-ctrl";
  const lblRondas=document.createElement("label"); lblRondas.className="red-ctrl-lbl"; lblRondas.textContent=TR("rondas_lbl"); lblRondas.htmlFor="redRondas";
  const sel=document.createElement("select"); sel.id="redRondas"; sel.className="red-ctrl-sel";
  for(const n of [1,3,5,10]){ const o=document.createElement("option"); o.value=String(n); o.textContent=n+" "+TR("ronda")+(n>1?"s":""); sel.appendChild(o); }
  sel.value=RED.rondas;
  sel.addEventListener("change",()=>{RED.rondas=sel.value;});
  // v1.3.1: DNS personalizado opcional (IPv4 canónica). Se mide junto a los
  // proveedores predefinidos; el backend lo valida con ipaddress y responde
  // 400 si la dirección no es válida (el catch de abajo lo muestra como aviso).
  const lblPers=document.createElement("label"); lblPers.className="red-ctrl-lbl"; lblPers.textContent=TR("red_dns_personalizado_lbl"); lblPers.htmlFor="redDnsPersonalizado";
  const inpPers=document.createElement("input"); inpPers.id="redDnsPersonalizado"; inpPers.className="red-ctrl-text"; inpPers.type="text"; inpPers.placeholder="94.140.14.14"; inpPers.value=RED.dnsPersonalizado||"";
  inpPers.addEventListener("change",()=>{RED.dnsPersonalizado=inpPers.value.trim();});
  const b=document.createElement("button"); b.id="btnBenchmark"; b.className="btn primario"; b.textContent=TR("red_medir_dns");
  b.addEventListener("click",async()=>{ b.disabled=true; b.textContent=TR("red_midiendo"); await medirDns(sel); });
  fila.appendChild(lblRondas); fila.appendChild(sel); fila.appendChild(lblPers); fila.appendChild(inpPers); fila.appendChild(b); t.appendChild(fila);
  const bm=RED.benchmark;
  if(bm&&bm.resultados&&bm.resultados.length){
    const dnsActivo=((RED.info&&RED.info.dns)||[])[0]||"";
    const tabla=document.createElement("table"); tabla.className="tabla-dns";
    const thead=document.createElement("thead");
    const hrow=document.createElement("tr");
    for(const c of [TR("servidor"),"DNS",TR("media"),TR("min"),TR("max"),TR("muestras"),TR("errores"),TR("accion")]){
      const h=document.createElement("th"); h.textContent=c;
      if([TR("media"),TR("min"),TR("max"),TR("muestras"),TR("errores")].includes(c))h.className="num";
      if(c===TR("accion"))h.className="th-accion";
      hrow.appendChild(h);
    }
    thead.appendChild(hrow); tabla.appendChild(thead);
    const tbody=document.createElement("tbody");
    for(const r of bm.resultados){
      const tr=document.createElement("tr");
      const tdNom=document.createElement("td"); tdNom.className="td-nombre";
      const tx=document.createElement("span"); tx.textContent=r.nombre; tdNom.appendChild(tx);
      if(r.rapido){const bg=document.createElement("span");bg.className="dns-badge rapido";bg.textContent=TR("mas_rapido");bg.title=TR("servidor_con_menor_latencia_media_en_este_benchm");tdNom.appendChild(bg);}
      if(dnsActivo&&r.dns===dnsActivo){const ba=document.createElement("span");ba.className="dns-badge actual";ba.textContent=TR("actual");ba.title=TR("coincide_con_el_servidor_dns_configurado_ahora_e");tdNom.appendChild(ba);}
      tr.appendChild(tdNom);
      const celda=(v,suf,cls)=>{const d=document.createElement("td");if(cls)d.className=cls;d.textContent=(v==null?"—":v)+(suf||"");tr.appendChild(d);};
      const ms=(v)=>v==null?"—":Number(v).toFixed(1)+" ms";
      const tdDns=document.createElement("td"); tdDns.className="td-dns";
      const prim=document.createElement("span"); prim.textContent=r.dns; tdDns.appendChild(prim);
      const provDns=DNS_PROVEEDORES.find(p=>p.primario===r.dns);
      if(provDns&&provDns.secundario){
        const sec=document.createElement("span"); sec.className="dns-sec"; sec.textContent=" / "+provDns.secundario;
        sec.title=TR("dns_secundario_que_se_aplicara_con_aplicar");
        tdDns.appendChild(sec);
      }
      tr.appendChild(tdDns);
      celda(ms(r.promedio),"","num");
      celda(ms(r.min),"","num");
      celda(ms(r.max),"","num");
      celda(r.muestras,"","num");
      celda(r.errores,"","num");
      const tdAcc=document.createElement("td"); tdAcc.className="td-accion";
      const prov=DNS_PROVEEDORES.find(p=>p.primario===r.dns);
      if(prov){
        const bp=document.createElement("button"); bp.className="btn btn-mini"; bp.textContent=TR("aplicar");
        bp.title="Aplica "+prov.primario+" (preferido) y "+prov.secundario+TR("alternativo_al_adaptador_activo");
        bp.addEventListener("click",async()=>{
          if(!window.confirm(TR("se_aplicara_el_dns")+prov.primario+" / "+prov.secundario+" ("+prov.nombre+TR("al_adaptador_activo_la_configuracion_de_red_camb")))return;
          await aplicarDns(prov.primario,prov.secundario,bp);
        });
        tdAcc.appendChild(bp);
      }else{
        const nota=document.createElement("span"); nota.className="subtitulo"; nota.textContent="—"; tdAcc.appendChild(nota);
      }
      tr.appendChild(tdAcc);
      tbody.appendChild(tr);
    }
    tabla.appendChild(tbody); t.appendChild(tabla);
    const mejor=bm.resultados.find(r=>r.rapido);
    if(mejor){
      const nota=document.createElement("div"); nota.className="subtitulo";
      nota.textContent=TR("dns_mas_rapido")+mejor.nombre+" ("+mejor.dns+TR("con")+mejor.promedio+TR("ms_de_media_en")+bm.rondas+TRP("rounds_suffix",bm.rondas);
      t.appendChild(nota);
    }
  }
  // Controles de cambio/restauración de DNS (antes vivían en «Limpieza rápida»).
  const filaDns=document.createElement("div"); filaDns.className="barra-seleccion red-dns-pie";
  const bRestaurar=document.createElement("button"); bRestaurar.className="btn btn-mini"; bRestaurar.textContent=TR("restaurar_dns_automatico_dhcp");
  bRestaurar.addEventListener("click",async()=>{
    bRestaurar.disabled=true; bRestaurar.textContent=TR("restaurando");
    redBloquearUI(true);
    try{
      const r=await api("/api/red/dns_restaurar",{adaptador:(RED.info&&RED.info.nombre)||""});
      RED.aviso=(r.ok?"✓ ":TR("k"))+(r.mensaje||r.error||"");
      await cargarRedInfo();
    }catch(err){ RED.aviso=TR("error")+(err&&err.message?err.message:String(err)); }
    finally{ redBloquearUI(false); }
    renderTabs();
  });
  filaDns.appendChild(bRestaurar); t.appendChild(filaDns);
  const estado=document.createElement("div"); estado.id="redDnsEstado"; estado.className="red-estado"+(RED.aviso?"":" oculto");
  if(RED.aviso)estado.textContent=RED.aviso;
  t.appendChild(estado);
  cont.appendChild(t);
}
// Aplica un par de DNS (primario + secundario opcional) y recarga la conexión.
async function aplicarDns(primario,secundario,btn){
  if(btn){btn.disabled=true;btn.textContent=TR("aplicando");}
  redBloquearUI(true);
  try{
    const cuerpo={primario,adaptador:(RED.info&&RED.info.nombre)||""};
    if(secundario)cuerpo.secundario=secundario;
    const r=await api("/api/red/dns_aplicar",cuerpo);
    RED.aviso=(r.ok?"✓ ":TR("k"))+(r.mensaje||r.error||"");
    await cargarRedInfo();
  }catch(err){ RED.aviso=TR("error")+(err&&err.message?err.message:String(err)); }
  finally{ redBloquearUI(false); }
  renderTabs();
}
// ---- v1.3.1: Puertos TCP y conexiones por proceso --------------------------
// GET /api/red/puertos (Get-NetTCPConnection + Get-Process): qué procesos
// tienen puertos abiertos o en escucha. El filtro rápido por estado (con
// «Escuchando» activo por defecto) y la búsqueda por puerto/proceso/PID
// repintan SOLO el <tbody> (mismo patrón que «inicioBuscador» en la
// pestaña Sistema), de modo que el foco del buscador se conserva intacto.
async function cargarRedPuertos(){
  RED.puertosCargando=true; renderTabs();
  try{
    const r=await apiGet("/api/red/puertos",90000);
    RED.puertos={conexiones:(r&&r.conexiones)||[]};
    RED.avisoPuertos=(r&&r.ok===false)?(r.error||TR("no_se_pudieron_leer_las_conexiones")):null;
  }catch(err){
    RED.puertos=null;
    RED.avisoPuertos=TR("error_al_consultar_los_puertos")+(err&&err.message?err.message:String(err));
  }finally{ RED.puertosCargando=false; renderTabs(); }
}
// Conexiones que pasan el filtro de estado activo y la búsqueda (puerto,
// dirección, estado, PID o proceso — todo se busca en una cadena común).
function redPuertosFiltradas(){
  const f=RED.filtroPuertos||"listen";
  const q=String(RED.busquedaPuertos||"").trim().toLowerCase();
  return ((RED.puertos&&RED.puertos.conexiones)||[]).filter(c=>{
    const est=String(c.estado||"").toLowerCase();
    if(f==="listen"&&est!=="listen")return false;
    if(f==="established"&&est!=="established")return false;
    if(!q)return true;
    const texto=[c.puerto_local,c.direccion_local,c.direccion_remota,
                 c.puerto_remoto,c.estado,c.pid,c.proceso].join(" ").toLowerCase();
    return texto.indexOf(q)>=0;
  });
}
// Badge de estado de una conexión: Listen = azul, Established = verde,
// el resto (TimeWait, CloseWait, ...) = gris tenue.
function redBadgeEstadoPuerto(estado){
  const est=String(estado||"").toLowerCase();
  const b=document.createElement("span");
  b.className="badge "+(est==="listen"?"badge-info":(est==="established"?"badge-ok":"badge-muted"));
  b.textContent=String(estado||"—");
  return b;
}
// Pinta las filas del tbody según el estado actual (filtro + búsqueda).
function redActualizarTbodyPuertos(){
  const tbody=$("redTbodyPuertos");
  if(!tbody)return;
  tbody.innerHTML="";
  const conns=redPuertosFiltradas();
  const total=(RED.puertos&&RED.puertos.conexiones)||[];
  const contador=$("redPuertosContador");
  if(contador)contador.textContent=RED.puertos?(conns.length+TR("of_sep")+total.length+TR("conexiones_suffix")):"";
  if(RED.puertosCargando){
    tbody.innerHTML='<tr><td colspan="6" class="td-vacio">' + TR("td_vacio_tracert") + '</td></tr>';
    return;
  }
  if(!RED.puertos){
    tbody.innerHTML='<tr><td colspan="6" class="td-vacio">' + TR("td_vacio_conexiones") + '</td></tr>';
    return;
  }
  if(!conns.length){
    tbody.innerHTML='<tr><td colspan="6" class="td-vacio">' + TR("td_vacio_filtro") + '</td></tr>';
    return;
  }
  for(const c of conns){
    const tr=document.createElement("tr");
    const tdPuerto=document.createElement("td"); tdPuerto.className="td-puerto"; tdPuerto.textContent=String(c.puerto_local==null?"—":c.puerto_local);
    const tdLocal=document.createElement("td"); tdLocal.className="td-ip"; tdLocal.textContent=c.direccion_local||"—";
    const tdRemoto=document.createElement("td"); tdRemoto.className="td-ip"; tdRemoto.textContent=(c.direccion_remota||"—")+(c.puerto_remoto?":"+c.puerto_remoto:"");
    const tdEstado=document.createElement("td"); tdEstado.appendChild(redBadgeEstadoPuerto(c.estado));
    const tdPid=document.createElement("td"); tdPid.textContent=String(c.pid==null?"—":c.pid);
    const tdProceso=document.createElement("td"); tdProceso.className="td-proceso"; tdProceso.textContent=c.proceso||"—";
    tr.appendChild(tdPuerto);tr.appendChild(tdLocal);tr.appendChild(tdRemoto);
    tr.appendChild(tdEstado);tr.appendChild(tdPid);tr.appendChild(tdProceso);
    tbody.appendChild(tr);
  }
}
// Cambia el filtro rápido (listen | established | todas) actualizando solo
// los chips y el <tbody>: la tarjeta no se repinta y el foco se conserva.
function redCambiarFiltroPuertos(f){
  RED.filtroPuertos=f||"listen";
  document.querySelectorAll("#redFiltrosPuertos .filtro-chip").forEach(ch=>{
    ch.classList.toggle("activo",(ch.dataset.filtro||"listen")===RED.filtroPuertos);
  });
  redActualizarTbodyPuertos();
}
// Actualiza la búsqueda (puerto / proceso / PID) y repinta solo el <tbody>.
function redBuscarPuertos(q){
  RED.busquedaPuertos=String(q==null?"":q);
  redActualizarTbodyPuertos();
}
function renderRedPuertos(cont){
  const t=tarjeta(TR("puertos_tcp_y_conexiones_por_proceso"),TR("puertos_en_escucha_y_conexiones_activas_con_el_p"));
  const cab=document.createElement("div"); cab.className="red-cab-tarjeta";
  cab.appendChild(t.querySelector("h2"));
  const contador=document.createElement("span"); contador.id="redPuertosContador"; contador.className="sistema-contador";
  const bAct=document.createElement("button"); bAct.id="btnActualizarPuertos"; bAct.className="btn btn-mini"; bAct.textContent=TR("actualizar");
  bAct.addEventListener("click",()=>{ RED.avisoPuertos=null; cargarRedPuertos(); });
  const der=document.createElement("div"); der.className="sistema-cab-der";
  // Filtros rápidos: Escuchando (activo por defecto) | Establecidas | Todas.
  const chips=document.createElement("div"); chips.id="redFiltrosPuertos"; chips.className="sistema-filtros";
  for(const [valor,etiqueta] of [["listen",TR("escuchando")],["established",TR("establecidas")],["todas",TR("todas")]]){
    const ch=document.createElement("button"); ch.type="button";
    ch.className="filtro-chip"+((RED.filtroPuertos||"listen")===valor?" activo":"");
    ch.dataset.filtro=valor; ch.textContent=etiqueta;
    ch.addEventListener("click",()=>redCambiarFiltroPuertos(ch.dataset.filtro));
    chips.appendChild(ch);
  }
  const buscador=document.createElement("input"); buscador.id="redBusquedaPuertos"; buscador.type="text";
  buscador.placeholder=TR("buscar_puerto_proceso_o_pid"); buscador.value=RED.busquedaPuertos||"";
  buscador.addEventListener("input",()=>redBuscarPuertos(buscador.value));
  der.appendChild(chips); der.appendChild(buscador); der.appendChild(bAct);
  const izq=document.createElement("div"); izq.className="sistema-cab-izq"; izq.appendChild(contador);
  cab.appendChild(izq); cab.appendChild(der);
  t.insertBefore(cab,t.firstChild);
  if(RED.avisoPuertos){
    const av=document.createElement("div"); av.className="sistema-aviso"; av.textContent=RED.avisoPuertos;
    t.appendChild(av);
  }
  const tabla=document.createElement("table"); tabla.className="tabla-puertos";
  const thead=document.createElement("thead");
  const hrow=document.createElement("tr");
  for(const c of [TR("puerto"),TR("direccion_local"),TR("remoto"),TR("estado"),TR("pid"),TR("proceso")]){
    const h=document.createElement("th"); h.textContent=c; hrow.appendChild(h);
  }
  thead.appendChild(hrow); tabla.appendChild(thead);
  const tbody=document.createElement("tbody"); tbody.id="redTbodyPuertos";
  tabla.appendChild(tbody); t.appendChild(tabla);
  cont.appendChild(t);
  redActualizarTbodyPuertos();
}
// ---- v1.3.1: IP pública y traza rápida (tracert) ---------------------------
// Arriba: «Consultar IP pública» (GET /api/red/ip_publica; sin conexión se
// muestra un aviso discreto, nunca un error). Abajo: campo de host +
// «Trazar ruta» (POST /api/red/tracert) con la salida en bloque
// monoespaciado y botón «Copiar salida».
async function consultarIpPublica(){
  RED.ipCargando=true; RED.avisoIp=null; renderTabs();
  try{
    const r=await apiGet("/api/red/ip_publica",15000);
    RED.ip=(r&&r.ok&&r.ip)?{ip:r.ip}:null;
    RED.avisoIp=(r&&r.ok)?null:(r&&r.error?String(r.error):TR("no_se_pudo_obtener_la_ip_publica"));
  }catch(err){
    RED.ip=null;
    RED.avisoIp=TR("sin_conexion_o_el_servicio_no_respondio")+(err&&err.message?err.message:String(err));
  }finally{ RED.ipCargando=false; renderTabs(); }
}
async function ejecutarTracert(){
  const inp=$("redHostTracert");
  const host=String((inp&&inp.value!=null?inp.value:(RED.hostTracert||""))||"").trim();
  if(!host){
    RED.avisoTracert=TR("escribe_un_host_o_una_ip_para_trazar_la_ruta");
    renderTabs(); return;
  }
  RED.hostTracert=host;
  RED.tracertCargando=true; RED.avisoTracert=null; renderTabs();
  try{
    const r=await api("/api/red/tracert",{host:host});
    RED.tracert=r;
    if(r&&r.ok===false)RED.avisoTracert=String(r.error||TR("la_traza_no_pudo_completarse"));
  }catch(err){
    RED.tracert=null;
    RED.avisoTracert=String(err&&err.message?err.message:err);
  }finally{ RED.tracertCargando=false; renderTabs(); }
}
function renderRedIpTracert(cont){
  const t=tarjeta(TR("ip_publica_y_traza_rapida_tracert"),TR("comprueba_tu_conexion_a_internet_y_la_ruta_hasta"));
  // Fila superior: consulta de IP pública + resultado (o aviso discreto).
  const filaIp=document.createElement("div"); filaIp.className="barra-seleccion red-ctrl";
  const bIp=document.createElement("button"); bIp.id="btnIpPublica"; bIp.className="btn primario";
  bIp.textContent=RED.ipCargando?TR("consultando"):TR("consultar_ip_publica");
  bIp.disabled=!!RED.ipCargando;
  bIp.addEventListener("click",()=>consultarIpPublica());
  filaIp.appendChild(bIp);
  if(RED.ip&&RED.ip.ip){
    const lbl=document.createElement("span"); lbl.className="red-ctrl-lbl"; lbl.textContent=TR("ip_publica_detectada");
    const val=document.createElement("span"); val.id="redIpValor"; val.className="red-ip-valor"; val.textContent=RED.ip.ip;
    filaIp.appendChild(lbl); filaIp.appendChild(val);
  }else if(RED.avisoIp){
    const av=document.createElement("span"); av.id="redIpAviso"; av.className="red-ip-aviso"; av.textContent=RED.avisoIp;
    filaIp.appendChild(av);
  }
  t.appendChild(filaIp);
  // Fila inferior: host + traza corta.
  const filaT=document.createElement("div"); filaT.className="barra-seleccion red-ctrl";
  const lblHost=document.createElement("label"); lblHost.className="red-ctrl-lbl"; lblHost.textContent=TR("host_2"); lblHost.htmlFor="redHostTracert";
  const inpHost=document.createElement("input"); inpHost.id="redHostTracert"; inpHost.className="red-ctrl-text"; inpHost.type="text";
  inpHost.placeholder=TR("k_1_1_1_1_o_cloudflare_com"); inpHost.value=RED.hostTracert||"";
  inpHost.addEventListener("change",()=>{RED.hostTracert=inpHost.value.trim();});
  const bT=document.createElement("button"); bT.id="btnTracert"; bT.className="btn primario";
  bT.textContent=RED.tracertCargando?TR("trazando"):TR("trazar_ruta");
  bT.disabled=!!RED.tracertCargando;
  bT.addEventListener("click",()=>ejecutarTracert());
  filaT.appendChild(lblHost); filaT.appendChild(inpHost); filaT.appendChild(bT);
  t.appendChild(filaT);
  if(RED.tracertCargando){
    const p=document.createElement("div"); p.className="subtitulo";
    p.textContent=TR("trazando_la_ruta_hasta_12_saltos_puede_tardar_un");
    t.appendChild(p);
  }else if(RED.avisoTracert){
    const av=document.createElement("div"); av.id="redTracertAviso"; av.className="red-estado";
    av.textContent=RED.avisoTracert;
    t.appendChild(av);
  }
  if(RED.tracert&&RED.tracert.salida){
    // Bloque monoespaciado con la salida de tracert (misma estética que la
    // salida de SFC/DISM) + botón «Copiar salida» al pie.
    const salida=document.createElement("div"); salida.id="redSalidaTracert";
    salida.className="salida-sistema"; salida.textContent=RED.tracert.salida;
    t.appendChild(salida);
    const pie=document.createElement("div"); pie.className="mant-salida-pie";
    const bCop=document.createElement("button"); bCop.id="btnCopiarTracert"; bCop.className="btn btn-mini"; bCop.textContent=TR("copiar_salida");
    bCop.addEventListener("click",async()=>{
      try{
        await api("/api/copy_clipboard",{texto:RED.tracert.salida});
        bCop.textContent=TR("copiado");
      }catch(e){ /* sin portapapeles disponible: no es crítico */ }
      setTimeout(()=>{bCop.textContent=TR("copiar_salida");},1200);
    });
    pie.appendChild(bCop); t.appendChild(pie);
  }
  cont.appendChild(t);
}
function renderRedAcciones(cont){
  const t=tarjeta(TR("limpieza_rapida_de_red"),TR("acciones_de_diagnostico_y_restablecimiento_requi"));
  const acciones=[["flushdns",TR("limpiar_cache_dns"),"ipconfig /flushdns",null],
                  ["renovar_ip",TR("renovar_ip"),TR("ipconfig_release_y_renew"),TR("la_conexion_se_cortara_temporalmente_durante_uno")],
                  ["winsock",TR("restablecer_winsock"),TR("netsh_winsock_reset_pide_reiniciar"),TR("se_restablece_el_catalogo_winsock_completo_requi")]];
  const g=document.createElement("div"); g.className="red-acciones-grid";
  for(const [clave,titulo,detalle,confirmacion] of acciones){
    const c=document.createElement("div"); c.className="red-accion";
    const h=document.createElement("div"); h.className="red-accion-titulo"; h.textContent=titulo;
    const cmd=document.createElement("div"); cmd.className="red-accion-cmd"; cmd.textContent=detalle;
    const b=document.createElement("button"); b.className="btn btn-mini red-accion-btn"; b.textContent=TR("ejecutar");
    b.addEventListener("click",async()=>{
      if(confirmacion&&!window.confirm(confirmacion+TR("continuar_2")))return;
      b.disabled=true; b.textContent=TR("ejecutando");
      redBloquearUI(true);
      try{
        const r=await api("/api/red/accion",{accion:clave});
        RED.avisoAcciones=(r.ok?"✓ ":TR("k"))+(r.resultado&&r.resultado.mensaje?r.resultado.mensaje:(r.error||TR("sin_mensaje")));
        if(r.resultado&&r.resultado.requiere_reinicio)RED.avisoAcciones+=TR("reinicia_el_equipo_para_aplicar_los_cambios");
        // Tras renovar la IP conviene releer el adaptador (cambia IP/DNS).
        if(clave==="renovar_ip"&&r.ok)await cargarRedInfo();
      }catch(err){
        RED.avisoAcciones=TR("error")+(err&&err.message?err.message:String(err));
      }finally{ redBloquearUI(false); }
      renderTabs();
    });
    c.appendChild(h); c.appendChild(cmd); c.appendChild(b); g.appendChild(c);
  }
  t.appendChild(g);
  // El mensaje de estas acciones vive SOLO en esta tarjeta (RED.avisoAcciones);
  // los de aplicar/restaurar DNS se muestran en «Benchmark de DNS» (RED.aviso).
  const estado=document.createElement("div"); estado.id="redAccionesEstado"; estado.className="red-estado"+(RED.avisoAcciones?"":" oculto");
  if(RED.avisoAcciones)estado.textContent=RED.avisoAcciones;
  t.appendChild(estado);
  cont.appendChild(t);
}
function renderRedEstabilidad(cont){
  const t=tarjeta(TR("prueba_de_estabilidad"),TR("latencia_jitter_y_perdida_de_paquetes_contra_un"));
  const fila=document.createElement("div"); fila.className="barra-seleccion red-ctrl";
  const lblHost=document.createElement("label"); lblHost.className="red-ctrl-lbl"; lblHost.textContent=TR("destino_lbl"); lblHost.htmlFor="redHost";
  const selHost=document.createElement("select"); selHost.id="redHost"; selHost.className="red-ctrl-sel";
  for(const [nom,ip] of [["Cloudflare","1.1.1.1"],["Google","8.8.8.8"],["Puerta de enlace","gateway"]]){
    const o=document.createElement("option"); o.value=ip; o.textContent=nom==="Puerta de enlace"?TR("puerta_enlace"):nom; selHost.appendChild(o);
  }
  selHost.value=RED.host;
  selHost.addEventListener("change",()=>{RED.host=selHost.value;});
  const lblPings=document.createElement("label"); lblPings.className="red-ctrl-lbl"; lblPings.textContent="Pings:"; lblPings.htmlFor="redPings";
  const inp=document.createElement("input"); inp.id="redPings"; inp.className="red-ctrl-num"; inp.type="number"; inp.min="4"; inp.max="60"; inp.value=RED.pings; inp.title=TR("numero_de_pings");
  inp.addEventListener("change",()=>{RED.pings=inp.value;});
  const b=document.createElement("button"); b.id="btnEstabilidad"; b.className="btn primario"; b.textContent=TR("probar_btn");
  b.addEventListener("click",async()=>{
    b.disabled=true; b.textContent=TR("probando");
    redBloquearUI(true);
    try{
      const host=selHost.value==="gateway"?((RED.info&&RED.info.gateway)||"1.1.1.1"):selHost.value;
      const r=await apiGet("/api/red/estabilidad?host="+encodeURIComponent(host)+"&pings="+encodeURIComponent(inp.value||"15"));
      RED.estabilidad=r.estabilidad;
    }catch(err){ RED.estabilidad={error:String(err&&err.message?err.message:err)}; }
    finally{ redBloquearUI(false); }
    renderTabs();
  });
  fila.appendChild(lblHost); fila.appendChild(selHost); fila.appendChild(lblPings); fila.appendChild(inp); fila.appendChild(b); t.appendChild(fila);
  const e=RED.estabilidad;
  if(e){
    const g=document.createElement("div"); g.className="metricas";
    const filas=[[TR("latencia_media"),e.promedio==null?"—":e.promedio+" ms"],[TR("min_max"),(e.min==null?"—":e.min+" ms")+" / "+(e.max==null?"—":e.max+" ms")],[TR("jitter"),e.jitter==null?"—":e.jitter+" ms"],[TR("perdida_de_paquetes"),e.perdida==null?"—":e.perdida+"%"],["Recibidos / Enviados",(e.recibidos==null?"—":e.recibidos)+" / "+(e.pings==null?"—":e.pings)],[TR("host"),e.host||"—"]];
    for(const [etiqueta,valor] of filas){
      const c=document.createElement("div"); c.className="metrica";
      const v=document.createElement("div"); v.className="valor"; v.textContent=valor;
      const ev=document.createElement("div"); ev.className="etiqueta"; ev.textContent=etiqueta;
      c.appendChild(v); c.appendChild(ev); g.appendChild(c);
    }
    t.appendChild(g);
    if(e.error){
      const nota=document.createElement("div"); nota.className="subtitulo"; nota.textContent=e.error;
      t.appendChild(nota);
    }
  }
  cont.appendChild(t);
}
// ---- Pestaña Sistema (Fase 3) ------------------------------------------------
// Independiente del escaneo: se puede usar sin haber escaneado discos.
// Estado persistente de la pestaña: sobrevive a los re-renderizados parciales
// (buscador, toggle de inicio, polling de mantenimiento) sin repetir peticiones.
const SISTEMA={inicio:null,discos:null,mant:null,filtro:"",filtroOrigen:"todos",cargandoInicio:false,cargandoDiscos:false,ocupadoInicioId:null,msgInicio:null,msgDiscos:null,msgMant:null,pollTimer:null,diag:null,cargandoDiag:false,msgDiag:null,msgRescate:null,ocupadoRescate:null,procesos:null,cargandoProcesos:false,agruparProcesos:true,autoProcesos:false,procTimer:null,ocupadoProceso:null,msgProcesos:null,servicios:null,cargandoServicios:false,ocupadoServicio:null,msgServicios:null,reportePrivacidad:false,reporteNota:"",modoJuego:false,ocupadoModoJuego:null,ocupadoReporte:null,msgReporte:null,info:null,cargandoInfo:false,elevando:false,msgElevar:null,winsat:null,cargandoWinsat:false,winsatTarea:null,winsatPollTimer:null,msgWinsat:null,winsatDetalles:false,gaming:null,cargandoGaming:false,msgGaming:null,tareas:null,cargandoTareas:false,filtroTareas:"",soloActivasTareas:false,mostrarWindowsTareas:false,msgTareas:null,ocupadoTareaId:null};
// Catálogo de tareas de mantenimiento — debe empatar con MANTENIMIENTO_ACCIONES
// en el backend Rust (src-tauri/src/sistema.rs).
// «lento» marca las acciones que piden confirmación (tardan varios minutos).
const MANT_TAREAS=[
  {accion:"sfc",titulo:"Comprobar integridad",cmd:"sfc /scannow",desc:"Escanea los archivos protegidos del sistema y repara los que estén dañados o corruptos.",lento:true},
  {accion:"dism_check",titulo:"Revisión rápida de imagen",cmd:"DISM /Online /Cleanup-Image /CheckHealth",desc:"Comprobación rápida del registro de la imagen: detecta daños conocidos en segundos.",lento:false},
  {accion:"dism_scan",titulo:"Escaneo profundo de imagen",cmd:"DISM /Online /Cleanup-Image /ScanHealth",desc:"Explora la imagen del sistema completa en busca de componentes dañados (más lenta).",lento:false},
  {accion:"dism_restore",titulo:"Reparar imagen del sistema",cmd:"DISM /Online /Cleanup-Image /RestoreHealth",desc:"Repara la imagen del sistema usando Windows Update. Puede tardar varios minutos.",lento:true}
];
// ---- Sección 0: Diagnóstico y Centro de Rescate (v1.3) ----------------------
// Tarjetas superiores de la pestaña «Sistema»: estado rápido del equipo,
// visor de errores críticos (BSOD/TDR/Kernel-Power) y acciones rápidas de
// rescate. GET /api/sistema/diagnostico alimenta las dos primeras;
// POST /api/sistema/rescate lanza las acciones del catálogo cerrado
// (RESCATE_ACCIONES debe empatar con acciones_rescate en el backend Rust,
// src-tauri/src/sistema.rs).
const RESCATE_ACCIONES=[
  {accion:"reiniciar_explorer",titulo:"Reiniciar Explorer",desc:"Recarga la barra de tareas, el Escritorio y el Explorador de archivos (útil si se congelan).",confirm:"Se reiniciará explorer.exe: la barra de tareas y las ventanas del Explorador se cerrarán y se volverán a abrir.\n\n¿Continuar?"},
  {accion:"reiniciar_audio",titulo:"Reiniciar audio",desc:"Reinicia el servicio «Audio de Windows» (Audiosrv). Requiere administrador.",confirm:"Se reiniciarán los servicios de audio del sistema. Requiere privilegios de administrador.\n\n¿Continuar?"},
  {accion:"limpiar_cache_iconos",titulo:"Limpiar caché de iconos",desc:"Borra la caché de iconos y miniaturas corruptas (iconcache_*.db / thumbcache_*.db).",confirm:"Se borrará la caché de iconos y miniaturas; se regenerará sola al recargar el Escritorio.\n\n¿Continuar?"},
  {accion:"purgar_windows_update",titulo:"Purgar caché de Windows Update",desc:"Vacía SoftwareDistribution\\Download parando wuauserv (repara descargas atascadas). Requiere administrador.",confirm:"Se detendrá Windows Update, se borrará la caché de descargas y el servicio se reiniciará. Requiere privilegios de administrador.\n\n¿Continuar?"},
  // v2.0.x: rescate avanzado (el catálogo del backend crece a 6 acciones).
  {accion:"purgar_ram_standby",titulo:"Purgar RAM standby",desc:"Limpia la memoria standby de Windows (NtSetSystemInformation) sin cerrar ninguna aplicación e informa de los MB liberados. Requiere administrador.",confirm:"Se purgará la caché de memoria standby para liberar RAM sin cerrar aplicaciones.\n\nRequiere privilegios de administrador.\n\n¿Continuar?"},
  {accion:"reparar_sistema",titulo:"Reparar sistema (DISM + SFC)",desc:"Ejecuta DISM /RestoreHealth y SFC /scannow en segundo plano (20-40 min). El progreso se sigue en «Mantenimiento y reparación de Windows». Requiere administrador.",confirm:"Se ejecutará la reparación de la imagen de Windows con DISM y un análisis de archivos del sistema con SFC, en segundo plano (puede tardar 20-40 min).\n\nSigue el progreso en la tarjeta «Mantenimiento y reparación de Windows».\n\nRequiere privilegios de administrador.\n\n¿Continuar?"}
];
// i18n (v2.0.x): catálogo mantenimiento/rescate mapeado por clave estable
// (accion). Los arrays conservan las etiquetas crudas (datos) y se traducen
// SOLO en el render mediante catTxt/mantLabel.
const MANT_RESCATE_I18N={
  sfc:{t:"mrc_sfc_t",d:"mrc_sfc_d"},
  dism_check:{t:"mrc_dism_check_t",d:"mrc_dism_check_d"},
  dism_scan:{t:"mrc_dism_scan_t",d:"mrc_dism_scan_d"},
  dism_restore:{t:"mrc_dism_restore_t",d:"mrc_dism_restore_d"},
  reiniciar_explorer:{t:"mrc_reiniciar_explorer_t",d:"mrc_reiniciar_explorer_d",c:"mrc_reiniciar_explorer_c"},
  reiniciar_audio:{t:"mrc_reiniciar_audio_t",d:"mrc_reiniciar_audio_d",c:"mrc_reiniciar_audio_c"},
  limpiar_cache_iconos:{t:"mrc_limpiar_cache_iconos_t",d:"mrc_limpiar_cache_iconos_d",c:"mrc_limpiar_cache_iconos_c"},
  purgar_windows_update:{t:"mrc_purgar_windows_update_t",d:"mrc_purgar_windows_update_d",c:"mrc_purgar_windows_update_c"},
  purgar_ram_standby:{t:"mrc_purgar_ram_standby_t",d:"mrc_purgar_ram_standby_d",c:"mrc_purgar_ram_standby_c"},
  reparar_sistema:{t:"mrc_reparar_sistema_t",d:"mrc_reparar_sistema_d",c:"mrc_reparar_sistema_c"}
};
function catTxt(obj,campo){
  const m=obj&&MANT_RESCATE_I18N[obj.accion];
  // El mapa usa claves cortas (t/d/c); los renders piden "titulo"/"desc"/"confirm".
  const k=m&&(campo==="titulo"?m.t:campo==="desc"?m.d:campo==="confirm"?m.c:null);
  return k?TR(k):((obj&&obj[campo])||"");
}
function mantLabel(est){
  const acc=est&&est.accion;
  let m=acc&&MANT_RESCATE_I18N[acc];
  if(!m&&est&&est.etiqueta){
    const t=MANT_TAREAS.find(x=>x.titulo===est.etiqueta)||RESCATE_ACCIONES.find(x=>x.titulo===est.etiqueta);
    if(t)m=MANT_RESCATE_I18N[t.accion];
  }
  const k=m&&m.t;
  return k?TR(k):((est&&(est.etiqueta||est.accion))||TR("tarea"));
}
// Fecha legible de un evento crítico («12/12/2026, 04:04»); sin fecha válida
// se muestra la cadena original (o «—»).
function fmtFechaEvento(iso){
  const t=Date.parse(String(iso||"").replace(" ","T"));
  if(!isFinite(t))return String(iso||"")||"—";
  const d=new Date(t);
  const pad=(n)=>String(n).padStart(2,"0");
  return pad(d.getDate())+"/"+pad(d.getMonth()+1)+"/"+d.getFullYear()+", "+pad(d.getHours())+":"+pad(d.getMinutes());
}
async function cargarDiagnostico(){
  SISTEMA.cargandoDiag=true; renderTabs();
  try{ SISTEMA.diag=await apiGet("/api/sistema/diagnostico",90000); }
  catch(err){ SISTEMA.diag={ok:false,error:String(err&&err.message?err.message:err)}; }
  finally{ SISTEMA.cargandoDiag=false; renderTabs(); }
}
function campoDiagHtml(etiqueta,valor){
  return '<div class="diag-campo"><div class="diag-campo-etiq">'+esc(etiqueta)+'</div><div class="diag-campo-valor">'+esc(valor)+"</div></div>";
}
// Tarjeta «Estado rápido del sistema»: barra de RAM con %, GB usados/total,
// tiempo encendido, edición/build de Windows y tamaño de pagefile.sys.
function renderDiagCard(cont){
  const d=SISTEMA.diag;
  const t=document.createElement("section");
  t.className="tarjeta"; t.id="tarjetaDiag";
  let h='<div class="sistema-cab"><div class="sistema-cab-izq"><h2>' + TR("diag_title") + '</h2></div>'+
    '<div class="sistema-cab-der"><button class="btn btn-mini" id="diagActualizar">' + TR("gaming_btn") + '</button></div></div>';
  if(SISTEMA.cargandoDiag&&!d){
    h+='<div class="subtitulo" style="margin:10px 0 0">' + TR("diag_loading") + '</div>';
  }else if(!d||d.ok===false){
    h+='<div class="sistema-estado error">' + TR("diag_err")+esc((d&&d.error)||TR("error_desconocido"))+"</div>";
  }else{
    const r=d.resumen||{};
    const pct=Math.max(0,Math.min(100,Number(r.ram_pct)||0));
    const gb=(b)=>fmtBytes(b);
    const build=r.so_build?(r.so_version?r.so_build+" ("+r.so_version+")":r.so_build):"—";
    h+='<div class="diag-ram">'+
        '<div class="diag-ram-cab"><span class="diag-campo-etiq">' + TR("diag_ram") + '</span><span class="diag-ram-pct">'+pct+"%</span></div>"+
        '<div class="barra diag-barra"><div class="diag-relleno" style="width:'+pct+'%"></div></div>'+
        '<div class="diag-ram-det">'+esc(gb(r.ram_usada||0)+TR("usados_de")+gb(r.ram_total||0))+"</div>"+
       "</div>";
    // v1.7.x: barra de carga de CPU (GetSystemTimes, dos muestras) y nº de
    // procesos activos; solo se muestra lo que el servidor pudo leer.
    const cpu=r.cpu||{};
    const cpuPct=(_numValido(cpu.pct))?Math.max(0,Math.min(100,Number(cpu.pct))):null;
    if(cpuPct!==null){
      const det=(cpu.nucleos?cpu.nucleos+TR("nucleos_logicos"):"")+
                TR("carga_instantanea");
      h+='<div class="diag-ram">'+
          '<div class="diag-ram-cab"><span class="diag-campo-etiq">' + TR("carga_cpu") + '</span><span class="diag-ram-pct">'+cpuPct+"%</span></div>"+
          '<div class="barra diag-barra"><div class="diag-relleno" style="width:'+cpuPct+'%"></div></div>'+
          '<div class="diag-ram-det">'+esc(det)+"</div>"+
         "</div>";
    }
    h+='<div class="diag-campos">'+
       campoDiagHtml(TR("encendido"),r.uptime||"—")+
       campoDiagHtml(TR("sistema"),r.so_edicion||"—")+
       campoDiagHtml("Build",build)+
       campoDiagHtml("Pagefile",_numValido(r.pagefile_bytes)?gb(r.pagefile_bytes):"—")+
       campoDiagHtml(TR("procesos_campo"),_numValido(r.procesos)?r.procesos:"—")+
       "</div>";
    // v1.6.0: hardware leído del Registro (CPU/GPU/modelo del equipo); solo
    // se muestra lo que el servidor pudo leer («»/[] se omiten).
    const hw=r.hardware||{};
    const hwCampos=[];
    if(hw.cpu)hwCampos.push(campoDiagHtml("CPU",hw.cpu));
    if(hw.gpu&&hw.gpu.length)hwCampos.push(campoDiagHtml("GPU",hw.gpu.join(", ")));
    if(hw.modelo_equipo)hwCampos.push(campoDiagHtml(TR("equipo"),hw.modelo_equipo));
    if(hwCampos.length)h+='<div class="diag-campos">'+hwCampos.join("")+"</div>";
    // v1.6.0: batería de laptop — solo si el equipo tiene batería.
    const bat=r.bateria;
    if(bat&&bat.presente===true){
      const estado=bat.cargando?TR("cargando"):(bat.ahorro_energia?TR("ahorro_de_energia"):TR("descargando"));
      const pct=(_numValido(bat.porcentaje))?bat.porcentaje+"%":TR("pct_desconocido");
      h+='<div class="diag-bateria"><span class="diag-campo-etiq">' + TR("bateria") + '</span> '+
         '<span class="diag-bateria-valor">'+esc(pct+" · "+estado)+"</span></div>";
    }
  }
  t.innerHTML=h;
  cont.appendChild(t);
  const b=$("diagActualizar");
  if(b)b.addEventListener("click",()=>{ SISTEMA.msgDiag=null; cargarDiagnostico(); });
}
// Tarjeta «Visor de errores críticos (BSOD / TDR / Kernel-Power)»: filas con
// badge de severidad, fecha legible, categoría, explicación y mensaje
// truncado. Estado vacío exacto: «Sin errores críticos recientes».
const EV_CAT_KEYS={"Kernel-Power":"ev_cat_kernelpower","Error crítico del sistema":"ev_cat_error_critico","Reinicio del driver de pantalla (TDR)":"ev_cat_tdr","Apagado inesperado":"ev_cat_apagado","Evento del sistema":"ev_cat_sistema"};
const EV_EXP_KEYS={"El equipo se reinició de forma inesperada: corte de energía, apagado forzado o pánico sin volcado.":"ev_exp_41","Fallo crítico registrado (BSOD/BugCheck o informe de error de Windows).":"ev_exp_1001","El driver de pantalla dejó de responder y Windows lo reinició (TDR): la pantalla parpadeó o se congeló un instante.":"ev_exp_4101","El registro de eventos indica que el sistema se apagó de forma inesperada.":"ev_exp_6008","Evento crítico registrado en el visor de eventos.":"ev_exp_default"};
function evSevTxt(v){const x=v||"crítica";return x==="crítica"?TR("ev_sev_critica"):(x==="advertencia"?TR("ev_sev_advertencia"):x);}
function evCatTxt(v){const x=v||"";const k=EV_CAT_KEYS[x];return k?TR(k):x;}
function evExpTxt(v){const x=v||"";const k=EV_EXP_KEYS[x];return k?TR(k):x;}
function renderErroresCard(cont){
  const d=SISTEMA.diag;
  const t=document.createElement("section");
  t.className="tarjeta"; t.id="tarjetaErrores";
  let h='<div class="sistema-cab"><div class="sistema-cab-izq"><h2>' + TR("ev_title") + '</h2></div></div>'+
    '<div class="subtitulo" style="margin:4px 0 0">' + TR("ev_sub") + '</div>';
  if(SISTEMA.cargandoDiag&&!d){
    h+='<div class="subtitulo" style="margin:10px 0 0">' + TR("ev_loading") + '</div>';
  }else if(!d||d.ok===false){
    h+='<div class="sistema-estado error">' + TR("ev_err")+esc((d&&d.error)||TR("error_desconocido"))+"</div>";
  }else{
    const evs=d.eventos||[];
    if(!evs.length){
      h+='<div class="diag-evento-vacio">' + TR("ev_empty") + '</div>';
    }else{
      for(const e of evs){
        const crit=(e.severidad||"crítica")==="crítica";
        h+='<div class="diag-evento">'+
            '<div class="diag-evento-cab"><span class="badge '+(crit?"badge-err":"badge-warn")+'">'+esc(evSevTxt(e.severidad))+"</span>"+
            '<span class="diag-evento-fecha">'+esc(fmtFechaEvento(e.fecha_iso))+"</span>"+
            '<span class="diag-evento-cat">'+esc(evCatTxt(e.categoria))+"</span></div>"+
            '<div class="diag-evento-exp">'+esc(evExpTxt(e.explicacion))+"</div>"+
            (e.mensaje?'<div class="diag-evento-msg" title="'+esc(e.mensaje)+'">'+esc(e.mensaje)+"</div>":"")+
           "</div>";
      }
    }
  }
  t.innerHTML=h;
  cont.appendChild(t);
}
// Tarjeta «Acciones rápidas de rescate»: los 4 botones del catálogo cerrado
// con descripción breve; cada uno pide confirmación y muestra el resultado en
// SISTEMA.msgRescate (aviso verde/ámbar reutilizando .sistema-estado).
function renderRescateCard(cont){
  const t=document.createElement("section");
  t.className="tarjeta"; t.id="tarjetaRescate";
  const cab=document.createElement("div"); cab.className="sistema-cab";
  const izq=document.createElement("div"); izq.className="sistema-cab-izq";
  const h2=document.createElement("h2"); h2.textContent=TR("acciones_rapidas_de_rescate");
  izq.appendChild(h2); cab.appendChild(izq);
  t.appendChild(cab);
  const sub=document.createElement("div"); sub.className="subtitulo";
  sub.textContent=TR("recuperaciones_rapidas_para_fallos_comunes_cada");
  t.appendChild(sub);
  if(SISTEMA.msgRescate){
    const m=document.createElement("div");
    m.className="sistema-estado"+(SISTEMA.msgRescate.charAt(0)==="⚠"?" error":"");
    m.textContent=SISTEMA.msgRescate; t.appendChild(m);
  }
  for(const a of RESCATE_ACCIONES){
    const fila=document.createElement("div"); fila.className="rescate-fila";
    const info=document.createElement("div"); info.className="rescate-info";
    const tit=document.createElement("div"); tit.className="rescate-titulo"; tit.textContent=catTxt(a,"titulo");
    const desc=document.createElement("div"); desc.className="rescate-desc"; desc.textContent=catTxt(a,"desc");
    info.appendChild(tit); info.appendChild(desc);
    const btn=document.createElement("button"); btn.className="btn btn-mini";
    btn.dataset.rescate=a.accion;
    btn.textContent=SISTEMA.ocupadoRescate===a.accion?TR("ejecutando"):TR("ejecutar");
    btn.disabled=!!SISTEMA.ocupadoRescate;
    btn.addEventListener("click",()=>ejecutarRescate(a.accion,btn));
    fila.appendChild(info); fila.appendChild(btn);
    t.appendChild(fila);
  }
  cont.appendChild(t);
}
async function ejecutarRescate(accion,btn){
  if(SISTEMA.ocupadoRescate)return;
  const def=RESCATE_ACCIONES.find(x=>x.accion===accion);
  if(!def)return;
  if(!window.confirm(catTxt(def,"confirm")))return;
  SISTEMA.ocupadoRescate=accion;
  if(btn){ btn.disabled=true; btn.textContent=TR("ejecutando"); }
  try{
    const r=await api("/api/sistema/rescate",{accion});
    SISTEMA.msgRescate=(r.ok?"✓ ":TR("k"))+(r.mensaje||r.error||"");
    // v2.0.x: DISM+SFC corre en segundo plano bajo el estado de mantenimiento:
    // se retoma el sondeo para que la tarjeta «Mantenimiento» muestre el progreso.
    if(accion==="reparar_sistema"&&r.ok)consultarMantEstado();
  }catch(err){
    SISTEMA.msgRescate=TR("k")+(err&&err.message?err.message:String(err));
  }finally{
    SISTEMA.ocupadoRescate=null;
    if(TAB==="sistema")renderTabs();
  }
}
// ---- v2.0.x: Estado gaming (solo lectura) ------------------------------------
// GET /api/sistema/estado_gaming: badges de solo lectura del estado gaming del
// equipo — Modo Juego (HKCU AutoGameModeEnabled), HAGS (HKLM HwSchMode) y
// VBS / Aislamiento de núcleo (Win32_DeviceGuard). Las acciones de corrección
// viven en «Ajustes de Windows 11» (tweaks) y en el Centro de Rescate.
async function cargarGaming(){
  if(SISTEMA.cargandoGaming)return;
  SISTEMA.cargandoGaming=true;
  try{ SISTEMA.gaming=await apiGet("/api/sistema/estado_gaming",40000); }
  catch(err){ SISTEMA.gaming={ok:false,error:String(err&&err.message?err.message:err)}; }
  finally{ SISTEMA.cargandoGaming=false; if(TAB==="sistema")renderTabs(); }
}
// Etiqueta/badge de un bloque gaming: «activado»=verde, «desactivado»/otro=gris,
// «habilitado_sin_ejecutar» y estados raros=aviso ámbar.
function gamingBadgeHtml(etiqueta,info){
  const est=(info&&info.estado)||"desconocido";
  let cls="badge-muted",txt=t("estado_desconocido");
  if(est==="activado"){cls="badge-ok";txt=t("estado_activado");}
  else if(est==="desactivado"){cls="badge-muted";txt=t("estado_desactivado");}
  else if(est==="habilitado_sin_ejecutar"){cls="badge-warn";txt=t("estado_habilitado_sin_ejecutar");}
  let det="";
  if(est==="activado"&&etiqueta===TR("hags"))det=TR("programacion_de_gpu_por_hardware_hwschmode_2");
  else if(est==="habilitado_sin_ejecutar"&&etiqueta===TR("vbs_aislamiento_de_nucleo"))det=TR("proteccion_basada_en_virtualizacion_lista_pero_i");
  return '<div class="gaming-campo"><span class="gaming-etiq">'+esc(etiqueta)+
    '</span><span class="badge '+cls+'">'+esc(txt)+'</span>'+
    (det?'<span class="gaming-det">'+esc(det)+"</span>":"")+"</div>";
}
function renderGamingCard(cont){
  const t=document.createElement("section");
  t.className="tarjeta"; t.id="tarjetaGaming";
  let h='<div class="sistema-cab"><div class="sistema-cab-izq"><h2>'+esc(TR("gaming_estado"))+'</h2></div>'+
    '<div class="sistema-cab-der"><button class="btn btn-mini" id="gamingActualizar">' + esc(TR("gaming_btn"))+'</button></div></div>'+
    '<div class="subtitulo">' + TR("gaming_sub") + '</div>';
  const g=SISTEMA.gaming;
  if(SISTEMA.cargandoGaming&&!g){
    h+='<div class="subtitulo">'+esc(TR("gaming_consultando"))+'</div>';
  }else if(!g||g.ok===false){
    h+='<div class="sistema-estado error">' + TR("gaming_err")+esc((g&&g.error)||TR("error_desconocido"))+"</div>";
  }else{
    h+='<div class="gaming-grid">'+
       gamingBadgeHtml(TR("modo_juego"),g.modo_juego)+
       gamingBadgeHtml(TR("hags"),g.hags)+
       gamingBadgeHtml(TR("vbs_aislamiento_de_nucleo"),g.vbs)+
       "</div>";
  }
  t.innerHTML=h;
  cont.appendChild(t);
  const b=$("gamingActualizar");
  if(b)b.addEventListener("click",()=>{ SISTEMA.gaming=null; cargarGaming(); });
}
// ---- v1.5.0: Reporte exportable, Monitor de procesos/RAM y Servicios clave --
function urlReporteDiagnostico(formato,privacidad,nota){
  const fmt=String(formato||"html").trim().toLowerCase();
  let url="/api/sistema/reporte?formato="+encodeURIComponent(fmt)+"&privacidad="+(privacidad?"1":"0");
  // v1.6.0: nota breve opcional del problema (el core la trunca a 400).
  const n=String(nota||"").trim();
  if(n)url+="&nota="+encodeURIComponent(n);
  return url;
}
async function descargarReporteDiagnostico(formato,btn){
  if(SISTEMA.ocupadoReporte)return;
  const fmt=String(formato||"html").trim().toLowerCase();
  const txtOrig=btn?btn.textContent:"";
  SISTEMA.ocupadoReporte=fmt;
  if(btn){ btn.disabled=true; btn.textContent=TR("prog_generando"); }
  try{
    const url=urlReporteDiagnostico(fmt,SISTEMA.reportePrivacidad,SISTEMA.reporteNota);
    const r=await fetch(url);
    if(!r.ok){
      let msg=TR("no_se_pudo_generar_el_reporte_http")+r.status+")";
      try{ const j=JSON.parse(await r.text()); if(j&&j.error)msg=j.error; }catch(e){}
      throw new Error(msg);
    }
    const blob=await r.blob();
    let nombre="dstforge_diagnostico."+fmt;
    const cd=String((r.headers&&r.headers.get?r.headers.get("Content-Disposition"):"")||"");
    const m=/filename="?([^";]+)"?/.exec(cd);
    if(m)nombre=m[1];
    const a=document.createElement("a");
    if(typeof URL!=="undefined"&&URL.createObjectURL)a.href=URL.createObjectURL(blob);
    a.download=nombre;
    document.body.appendChild(a); a.click();
    if(a.remove)a.remove();
    if(typeof URL!=="undefined"&&URL.revokeObjectURL&&a.href){
      const href=a.href;
      setTimeout(()=>{ try{ URL.revokeObjectURL(href); }catch(e){} },2000);
    }
    SISTEMA.msgReporte="\u2713 "+TR("reporte_exportado")+nombre+")"+(SISTEMA.reportePrivacidad?TR("modo_privacidad_suf"):".");
  }catch(err){
    SISTEMA.msgReporte=TR("k")+(err&&err.message?err.message:String(err));
  }finally{
    SISTEMA.ocupadoReporte=null;
    if(btn){ btn.disabled=false; btn.textContent=txtOrig; }
    if(TAB==="sistema")renderTabs();
  }
}
function renderReporteCard(cont){
  const t=document.createElement("section");
  t.className="tarjeta"; t.id="tarjetaReporte";
  const cab=document.createElement("div"); cab.className="sistema-cab";
  const izq=document.createElement("div"); izq.className="sistema-cab-izq";
  const h2=document.createElement("h2"); h2.textContent=TR("reporte_de_diagnostico_exportable");
  izq.appendChild(h2); cab.appendChild(izq); t.appendChild(cab);

  const sub=document.createElement("div"); sub.className="subtitulo";
  sub.textContent=TR("genera_un_resumen_completo_hardware_s_m_a_r_t_nv");
  t.appendChild(sub);

  // v1.6.0: nota breve opcional del problema: se adjunta a la exportación
  // (?nota=...), se trunca a 400 caracteres y se muestra destacada en la
  // cabecera del reporte (escapada contra XSS en el backend).
  const filaNota=document.createElement("div"); filaNota.className="barra-seleccion";
  const lblNota=document.createElement("label"); lblNota.className="alm-lbl";
  const inpNota=document.createElement("input"); inpNota.type="text"; inpNota.id="inpReporteNota";
  inpNota.className="alm-input"; inpNota.maxLength=400;
  inpNota.placeholder=TR("nota_breve_del_problema_opcional");
  inpNota.value=String(SISTEMA.reporteNota||"");
  inpNota.addEventListener("input",()=>{
    SISTEMA.reporteNota=inpNota.value.slice(0,400);
    for(const b of document.querySelectorAll("#tarjetaReporte [data-formato]")){
      b.dataset.url=urlReporteDiagnostico(b.dataset.formato,SISTEMA.reportePrivacidad,SISTEMA.reporteNota);
    }
  });
  lblNota.appendChild(inpNota); filaNota.appendChild(lblNota);
  t.appendChild(filaNota);

  if(SISTEMA.msgReporte){
    const est=document.createElement("div");
    est.className="sistema-estado"+(SISTEMA.msgReporte.charAt(0)==="\u26a0"?" error":"");
    est.textContent=SISTEMA.msgReporte;
    t.appendChild(est);
  }

  const barra=document.createElement("div"); barra.className="reporte-controles";
  const lbl=document.createElement("label"); lbl.className="reporte-priv-label";
  const chk=document.createElement("input"); chk.type="checkbox"; chk.id="chkReportePrivacidad";
  chk.checked=!!SISTEMA.reportePrivacidad;
  const txtChk=document.createElement("span");
  txtChk.textContent=TR("modo_privacidad_ocultar_usuario_equipo_ip_public");
  lbl.appendChild(chk); lbl.appendChild(txtChk);
  barra.appendChild(lbl);

  const btns=document.createElement("div"); btns.className="reporte-botones";
  const enlaces=[];
  for(const [fmt,etiq] of [["html",TR("exportar")+" HTML"],["json",TR("exportar")+" JSON"],["zip",TR("exportar")+" ZIP"]]){
    const b=document.createElement("button"); b.type="button"; b.className="btn btn-mini";
    b.dataset.formato=fmt;
    b.dataset.url=urlReporteDiagnostico(fmt,SISTEMA.reportePrivacidad,SISTEMA.reporteNota);
    b.disabled=!!SISTEMA.ocupadoReporte;
    b.textContent=SISTEMA.ocupadoReporte===fmt?TR("prog_generando"):etiq;
    b.addEventListener("click",()=>descargarReporteDiagnostico(fmt,b));
    enlaces.push(b);
    btns.appendChild(b);
  }
  chk.addEventListener("change",()=>{
    SISTEMA.reportePrivacidad=!!chk.checked;
    for(const b of enlaces){
      b.dataset.url=urlReporteDiagnostico(b.dataset.formato,SISTEMA.reportePrivacidad,SISTEMA.reporteNota);
    }
  });
  barra.appendChild(btns);
  t.appendChild(barra);
  cont.appendChild(t);
}

function detenerAutoProcesos(){
  if(SISTEMA.procTimer){
    clearInterval(SISTEMA.procTimer);
    SISTEMA.procTimer=null;
  }
  SISTEMA.autoProcesos=false;
}
function configurarAutoProcesos(activo){
  if(!activo){
    detenerAutoProcesos();
    return;
  }
  if(SISTEMA.procTimer)clearInterval(SISTEMA.procTimer);
  SISTEMA.autoProcesos=true;
  SISTEMA.procTimer=setInterval(()=>{
    if(TAB!=="sistema"){ detenerAutoProcesos(); return; }
    if(!SISTEMA.cargandoProcesos&&!SISTEMA.ocupadoProceso)cargarProcesos(true);
  },3000);
}
async function cargarProcesos(silencioso){
  if(SISTEMA.cargandoProcesos)return;
  SISTEMA.cargandoProcesos=true;
  if(!silencioso&&TAB==="sistema")renderTabs();
  try{
    const url="/api/sistema/procesos?limite=25&agrupar="+(SISTEMA.agruparProcesos?"1":"0");
    const r=await apiGet(url,30000);
    if(r&&Array.isArray(r.procesos)){
      SISTEMA.procesos=r;
    }else if(r&&r.ok===false){
      SISTEMA.procesos={ok:false,procesos:[],error:r.error||TR("error_desconocido")};
    }else{
      SISTEMA.procesos={ok:true,procesos:[],total_procesos:0,asistente_ram:null};
    }
  }catch(err){
    SISTEMA.procesos={ok:false,procesos:[],error:String(err&&err.message?err.message:err)};
  }finally{
    SISTEMA.cargandoProcesos=false;
    if(TAB==="sistema")renderTabs();
  }
}
async function ejecutarTerminarProceso(opciones,etiquetaConfirm,btn){
  if(SISTEMA.ocupadoProceso)return;
  const msg=TR("se_cerrara_forzosamente")+etiquetaConfirm+TR("guarda_cualquier_trabajo_sin_guardar_antes_de_co");
  if(!window.confirm(msg))return;
  const clave=String(opciones.nombre||opciones.pid||"proc");
  SISTEMA.ocupadoProceso=clave;
  if(btn){ btn.disabled=true; btn.textContent=TR("cerrando"); }
  try{
    const r=await api("/api/sistema/procesos/terminar",opciones);
    SISTEMA.msgProcesos=(r.ok?"\u2713 ":TR("k"))+(r.mensaje||r.error||TR("proceso_finalizado"));
    await cargarProcesos(true);
  }catch(err){
    SISTEMA.msgProcesos=TR("k")+(err&&err.message?err.message:String(err));
  }finally{
    SISTEMA.ocupadoProceso=null;
    if(TAB==="sistema")renderTabs();
  }
}
// v1.6.0: perfil reversible «Modo Juego / IA»: cambia el plan de energía
// usando el endpoint existente de Ajustes (POST /api/ajustes/energia/plan).
// Si el plan GUID no existe en el equipo (portátiles recortados) se avisa
// sin romper nada; «Volver a Equilibrado» revierte al plan por defecto.
async function cambiarPlanModoJuego(guid,activar,btn){
  if(SISTEMA.ocupadoModoJuego)return;
  SISTEMA.ocupadoModoJuego=true;
  if(btn){ btn.disabled=true; btn.textContent=activar?TR("prog_activando"):TR("prog_revirtiendo"); }
  SISTEMA.msgProcesos=null;
  if(TAB==="sistema")renderTabs();
  try{
    const r=await api("/api/ajustes/energia/plan",{guid});
    if(r.ok){
      SISTEMA.modoJuego=!!activar;
      SISTEMA.msgProcesos=(activar
        ?TR("modo_juego_ia_activado_plan_alto_rendimiento_app")
        :TR("plan_equilibrado_restaurado_modo_juego_ia_desact"));
    }else{
      SISTEMA.msgProcesos=TR("k")+(r.mensaje||r.error||TR("no_se_pudo_cambiar_el_plan_de_energia"));
    }
  }catch(err){
    SISTEMA.msgProcesos=TR("k")+(err&&err.message?err.message:String(err));
  }finally{
    SISTEMA.ocupadoModoJuego=null;
    if(TAB==="sistema")renderTabs();
  }
}
function renderProcesosCard(cont){
  const datos=SISTEMA.procesos;
  const t=document.createElement("section");
  t.className="tarjeta"; t.id="tarjetaProcesos";

  const cab=document.createElement("div"); cab.className="sistema-cab";
  const izq=document.createElement("div"); izq.className="sistema-cab-izq";
  const h2=document.createElement("h2"); h2.textContent=TR("proc_mon_title");
  izq.appendChild(h2);
  if(datos&&datos.ok&&_numValido(datos.total_procesos)&&datos.total_procesos>0){
    const cnt=document.createElement("span"); cnt.className="sistema-contador";
    cnt.textContent=fmtNum(datos.total_procesos)+TR("procesos_activos_suf");
    izq.appendChild(cnt);
  }
  cab.appendChild(izq);

  const der=document.createElement("div"); der.className="sistema-cab-der proc-controles";
  const lblAgr=document.createElement("label"); lblAgr.className="proc-chk-label";
  const chkAgr=document.createElement("input"); chkAgr.type="checkbox"; chkAgr.id="chkProcAgrupar";
  chkAgr.checked=!!SISTEMA.agruparProcesos;
  chkAgr.addEventListener("change",()=>{
    SISTEMA.agruparProcesos=!!chkAgr.checked;
    cargarProcesos(false);
  });
  const spAgr=document.createElement("span"); spAgr.textContent=TR("agrupar_por_app");
  lblAgr.appendChild(chkAgr); lblAgr.appendChild(spAgr);

  const lblAuto=document.createElement("label"); lblAuto.className="proc-chk-label";
  const chkAuto=document.createElement("input"); chkAuto.type="checkbox"; chkAuto.id="chkProcAuto";
  chkAuto.checked=!!SISTEMA.autoProcesos;
  chkAuto.addEventListener("change",()=>{
    configurarAutoProcesos(!!chkAuto.checked);
  });
  const spAuto=document.createElement("span"); spAuto.textContent=TR("auto_actualizar_3s");
  lblAuto.appendChild(chkAuto); lblAuto.appendChild(spAuto);

  const btnAct=document.createElement("button"); btnAct.type="button";
  btnAct.className="btn btn-mini"; btnAct.id="procActualizar";
  btnAct.disabled=!!SISTEMA.cargandoProcesos;
  btnAct.textContent=SISTEMA.cargandoProcesos?TR("consultando"):TR("actualizar");
  btnAct.addEventListener("click",()=>{ SISTEMA.msgProcesos=null; cargarProcesos(false); });

  der.appendChild(lblAgr); der.appendChild(lblAuto); der.appendChild(btnAct);
  cab.appendChild(der);
  t.appendChild(cab);

  if(SISTEMA.msgProcesos){
    const est=document.createElement("div");
    est.className="sistema-estado"+(SISTEMA.msgProcesos.charAt(0)==="\u26a0"?" error":"");
    est.textContent=SISTEMA.msgProcesos;
    t.appendChild(est);
  }

  // Subpanel «Preparar RAM para IA / Juego»
  const asist=datos&&datos.ok&&datos.asistente_ram&&typeof datos.asistente_ram==="object"?datos.asistente_ram:null;
  if(asist&&_numValido(asist.ram_total_bytes)&&asist.ram_total_bytes>0){
    const box=document.createElement("div"); box.className="asistente-ram";
    const tit=document.createElement("div"); tit.className="asistente-ram-cab";
    const nom=document.createElement("span"); nom.className="asistente-ram-titulo";
    nom.textContent=TR("preparar_ram_para_ia_juego");
    const resTxt=document.createElement("span"); resTxt.className="asistente-ram-resumen";
    resTxt.textContent=TR("asist_ram_resumen",{
      disp:fmtBytes(asist.ram_disponible_bytes||0),
      rec:fmtBytes(asist.recuperable_bytes||0),
      libres:fmtBytes(asist.ram_disponible_estimada_bytes||asist.ram_disponible_bytes||0)});
    tit.appendChild(nom); tit.appendChild(resTxt);
    box.appendChild(tit);

    // v1.6.0: perfil reversible «Modo Juego / IA»: activa el plan de energía
    // de Alto Rendimiento (endpoint existente de Ajustes) y destaca las apps
    // cerrables de la lista para liberar RAM. «Volver a Equilibrado» revierte.
    const GUID_ALTO_RENDIMIENTO="8c5e7fda-e8bf-4a96-9a85-a6e23a8c635c";
    const GUID_EQUILIBRADO="381b4222-f694-41f0-9685-ff5bb260df2e";
    const ctrlModo=document.createElement("div"); ctrlModo.className="asistente-ram-modo";
    const bJuego=document.createElement("button"); bJuego.type="button";
    bJuego.className="btn primario btn-mini"; bJuego.id="btnModoJuego";
    bJuego.disabled=!!SISTEMA.ocupadoModoJuego;
    bJuego.textContent=SISTEMA.modoJuego?TR("modo_juego_ia_activo"):TR("activar_modo_juego_ia");
    bJuego.addEventListener("click",()=>cambiarPlanModoJuego(GUID_ALTO_RENDIMIENTO,true,bJuego));
    const bEqui=document.createElement("button"); bEqui.type="button";
    bEqui.className="btn btn-mini"; bEqui.id="btnModoEquilibrado";
    bEqui.disabled=!!SISTEMA.ocupadoModoJuego;
    bEqui.textContent=TR("volver_equilibrado");
    bEqui.addEventListener("click",()=>cambiarPlanModoJuego(GUID_EQUILIBRADO,false,bEqui));
    ctrlModo.appendChild(bJuego); ctrlModo.appendChild(bEqui);
    box.appendChild(ctrlModo);
    if(SISTEMA.modoJuego){
      const notaModo=document.createElement("div"); notaModo.className="asistente-ram-nota";
      notaModo.textContent=TR("modo_juego_ia_activo_alto_rendimiento_las_apps_c");
      box.appendChild(notaModo);
    }

    const cands=Array.isArray(asist.candidatos)?asist.candidatos:[];
    if(!cands.length){
      const limpio=document.createElement("div"); limpio.className="asistente-ram-vacio";
      limpio.textContent=TR("no_se_detectaron_aplicaciones_pesadas_en_segundo");
      box.appendChild(limpio);
    }else{
      const lista=document.createElement("div"); lista.className="asistente-ram-lista";
      for(const c of cands){
        const item=document.createElement("div"); item.className="asistente-ram-item";
        if(SISTEMA.modoJuego)item.className+=" modo-juego-destacado";
        const info=document.createElement("span"); info.className="asistente-ram-app";
        info.textContent=(c.etiqueta||c.nombre)+" ("+fmtNum(c.instancias||1)+") \u2014 "+fmtBytes(c.ram_bytes||0);
        const bCerrar=document.createElement("button"); bCerrar.type="button";
        bCerrar.className="btn btn-mini";
        bCerrar.dataset.asistenteApp=String(c.nombre||"");
        bCerrar.disabled=!!SISTEMA.ocupadoProceso;
        bCerrar.textContent=SISTEMA.ocupadoProceso===c.nombre?TR("cerrando"):TR("cerrar");
        bCerrar.addEventListener("click",()=>ejecutarTerminarProceso({nombre:c.nombre},(c.etiqueta||c.nombre),bCerrar));
        item.appendChild(info); item.appendChild(bCerrar);
        lista.appendChild(item);
      }
      box.appendChild(lista);
    }
    t.appendChild(box);
  }

  if(SISTEMA.cargandoProcesos&&!datos){
    const p=document.createElement("div"); p.className="subtitulo"; p.style.margin="10px 0 0";
    p.textContent=TR("consultando_procesos");
    t.appendChild(p);
  }else if(!datos){
    const p=document.createElement("div"); p.className="subtitulo"; p.style.margin="10px 0 0";
    p.textContent=TR("pulsa_actualizar_para_inspeccionar_el_uso_de_ram");
    t.appendChild(p);
  }else if(datos.ok===false){
    const e=document.createElement("div"); e.className="sistema-estado error";
    e.textContent=TR("no_se_pudieron_leer_los_procesos")+(datos.error||TR("error_desconocido"));
    t.appendChild(e);
  }else{
    const procs=Array.isArray(datos.procesos)?datos.procesos:[];
    if(!procs.length){
      const p=document.createElement("div"); p.className="subtitulo"; p.style.margin="10px 0 0";
      p.textContent=TR("sin_procesos_para_mostrar");
      t.appendChild(p);
    }else{
      const tabla=document.createElement("table"); tabla.className="tabla-sistema tabla-procesos solo-avanzado";
      const thead=document.createElement("thead");
      const trh=document.createElement("tr");
      for(const [col,cls] of [[TR("proceso"),""],["RAM","num"],["CPU","num"],[datos.agrupado!==false?TR("instancias"):TR("pid"),"num"],[TR("accion"),"th-accion"]]){
        const th=document.createElement("th"); th.textContent=col;
        if(cls)th.className=cls;
        trh.appendChild(th);
      }
      thead.appendChild(trh); tabla.appendChild(thead);
      const tbody=document.createElement("tbody");
      for(const p of procs){
        const tr=document.createElement("tr");
        const tdNom=document.createElement("td"); tdNom.className="td-programa"; tdNom.textContent=p.nombre||"—";
        const tdRam=document.createElement("td"); tdRam.className="num"; tdRam.textContent=fmtBytes(p.ram_bytes||0);
        const tdCpu=document.createElement("td"); tdCpu.className="num"; tdCpu.textContent=(Number(p.cpu_pct)||0).toFixed(1)+"%";
        const tdInst=document.createElement("td"); tdInst.className="num";
        tdInst.textContent=datos.agrupado!==false?fmtNum(p.instancias||1):String(p.pid||"—");
        const tdAcc=document.createElement("td"); tdAcc.className="td-accion";
        if(p.protegido||p.terminable===false){
          const bdg=document.createElement("span"); bdg.className="badge badge-muted proc-badge-prot";
          bdg.textContent=TR("protegido");
          bdg.title=TR("proceso_critico_del_sistema_o_de_dstforge_no_se_pe");
          tdAcc.appendChild(bdg);
        }else{
          const btnF=document.createElement("button"); btnF.type="button";
          btnF.className="btn btn-mini";
          const usarNombre=datos.agrupado!==false&&(Number(p.instancias)||1)>1;
          const payload=usarNombre?{nombre:p.nombre}:{pid:p.pid};
          const etq=usarNombre?(p.nombre+" ("+p.instancias+TR("instancias")):(p.nombre+" (PID "+p.pid+")");
          btnF.dataset.procAccion=usarNombre?String(p.nombre):String(p.pid);
          btnF.disabled=!!SISTEMA.ocupadoProceso;
          btnF.textContent=TR("finalizar_proceso");
          btnF.addEventListener("click",()=>ejecutarTerminarProceso(payload,etq,btnF));
          tdAcc.appendChild(btnF);
        }
        tr.appendChild(tdNom); tr.appendChild(tdRam); tr.appendChild(tdCpu);
        tr.appendChild(tdInst); tr.appendChild(tdAcc);
        tbody.appendChild(tr);
      }
      tabla.appendChild(tbody);
      t.appendChild(tabla);
    }
  }
  cont.appendChild(t);
}

async function cargarServicios(){
  if(SISTEMA.cargandoServicios)return;
  SISTEMA.cargandoServicios=true;
  if(TAB==="sistema")renderTabs();
  try{
    const r=await apiGet("/api/sistema/servicios",30000);
    if(r&&Array.isArray(r.servicios)){
      SISTEMA.servicios=r;
    }else if(r&&r.ok===false){
      SISTEMA.servicios={ok:false,admin:false,servicios:[],error:r.error||TR("error_desconocido")};
    }else{
      SISTEMA.servicios={ok:true,admin:false,servicios:[]};
    }
  }catch(err){
    SISTEMA.servicios={ok:false,admin:false,servicios:[],error:String(err&&err.message?err.message:err)};
  }finally{
    SISTEMA.cargandoServicios=false;
    if(TAB==="sistema")renderTabs();
  }
}
async function ejecutarReiniciarServicio(nombre,etiqueta,btn){
  if(SISTEMA.ocupadoServicio)return;
  const msg=TR("se_reiniciara_el_servicio")+(etiqueta||nombre)+TR("close_paren_pfx")+nombre+TR("requiere_privilegios_de_administrador_reiniciar");
  if(!window.confirm(msg))return;
  SISTEMA.ocupadoServicio=nombre;
  if(btn){ btn.disabled=true; btn.textContent=TR("reiniciando"); }
  try{
    const r=await api("/api/sistema/servicios/reiniciar",{nombre});
    SISTEMA.msgServicios=(r.ok?"\u2713 ":TR("k"))+(r.mensaje||r.error||TR("servicio_reiniciado"));
    await cargarServicios();
  }catch(err){
    SISTEMA.msgServicios=TR("k")+(err&&err.message?err.message:String(err));
  }finally{
    SISTEMA.ocupadoServicio=null;
    if(TAB==="sistema")renderTabs();
  }
}
const SRV_LABEL_KEYS={Spooler:"srv_spooler",Audiosrv:"srv_audiosrv",WSearch:"srv_wsearch",wuauserv:"srv_wuauserv",Dnscache:"srv_dnscache",bthserv:"srv_bthserv"};
const SRV_ESTADO_KEYS={"En ejecución":"srv_en_ejecucion","Detenido":"srv_detenido","Pausado":"srv_pausado","Iniciando":"srv_iniciando","Deteniendo":"srv_deteniendo","Desconocido":"srv_desconocido"};
const SRV_NOTA_KEYS={Dnscache:"srv_nota_dnscache"};
function srvLabel(s){const k=s&&SRV_LABEL_KEYS[s.nombre];return k?TR(k):((s&&(s.etiqueta||s.nombre))||"");}
function srvEstado(s,activo){const es=s&&s.estado;const k=es&&SRV_ESTADO_KEYS[es];if(k)return TR(k);return es||(activo?TR("en_ejecucion"):TR("srv_detenido"));}
function srvNota(s){const k=s&&SRV_NOTA_KEYS[s.nombre];return k?TR(k):((s&&s.nota)||"");}
function renderServiciosCard(cont){
  const datos=SISTEMA.servicios;
  const t=document.createElement("section");
  t.className="tarjeta solo-avanzado"; t.id="tarjetaServicios";

  const cab=document.createElement("div"); cab.className="sistema-cab";
  const izq=document.createElement("div"); izq.className="sistema-cab-izq";
  const h2=document.createElement("h2"); h2.textContent=TR("servicios_clave_de_windows");
  izq.appendChild(h2); cab.appendChild(izq);
  const der=document.createElement("div"); der.className="sistema-cab-der";
  const btnAct=document.createElement("button"); btnAct.type="button";
  btnAct.className="btn btn-mini"; btnAct.id="serviciosActualizar";
  btnAct.disabled=!!SISTEMA.cargandoServicios;
  btnAct.textContent=SISTEMA.cargandoServicios?TR("consultando"):TR("actualizar");
  btnAct.addEventListener("click",()=>{ SISTEMA.msgServicios=null; cargarServicios(); });
  der.appendChild(btnAct); cab.appendChild(der);
  t.appendChild(cab);

  const sub=document.createElement("div"); sub.className="subtitulo";
  sub.textContent=TR("estado_en_vivo_y_reinicio_rapido_del_catalogo_se");
  t.appendChild(sub);

  if(datos&&datos.ok&&datos.admin===false){
    const av=document.createElement("div"); av.className="sistema-aviso";
    av.textContent=TR("sin_privilegios_de_administrador_puedes_consulta");
    t.appendChild(av);
  }
  if(SISTEMA.msgServicios){
    const est=document.createElement("div");
    est.className="sistema-estado"+(SISTEMA.msgServicios.charAt(0)==="\u26a0"?" error":"");
    est.textContent=SISTEMA.msgServicios;
    t.appendChild(est);
  }

  if(SISTEMA.cargandoServicios&&!datos){
    const p=document.createElement("div"); p.className="subtitulo"; p.style.margin="10px 0 0";
    p.textContent=TR("consultando_servicios");
    t.appendChild(p);
  }else if(!datos){
    const p=document.createElement("div"); p.className="subtitulo"; p.style.margin="10px 0 0";
    p.textContent=TR("pulsa_actualizar_para_consultar_el_estado_de_los");
    t.appendChild(p);
  }else if(datos.ok===false){
    const e=document.createElement("div"); e.className="sistema-estado error";
    e.textContent=TR("no_se_pudieron_consultar_los_servicios")+(datos.error||TR("error_desconocido"));
    t.appendChild(e);
  }else{
    const srvs=Array.isArray(datos.servicios)?datos.servicios:[];
    if(!srvs.length){
      const p=document.createElement("div"); p.className="subtitulo"; p.style.margin="10px 0 0";
      p.textContent=TR("sin_datos_de_servicios_clave");
      t.appendChild(p);
    }else{
      const lista=document.createElement("div"); lista.className="srv-lista";
      for(const s of srvs){
        const fila=document.createElement("div"); fila.className="srv-fila";
        const info=document.createElement("div"); info.className="srv-info";
        const cabFila=document.createElement("div"); cabFila.className="srv-fila-cab";
        const nom=document.createElement("span"); nom.className="srv-titulo";
        nom.textContent=srvLabel(s);
        const cod=document.createElement("span"); cod.className="srv-codigo";
        cod.textContent="("+s.nombre+")";
        const activo=String(s.estado||"").toLowerCase()==="running";
        const bdg=document.createElement("span");
        bdg.className="badge "+(activo?"badge-ok":"badge-warn");
        bdg.textContent=srvEstado(s,activo);
        cabFila.appendChild(nom); cabFila.appendChild(cod); cabFila.appendChild(bdg);
        info.appendChild(cabFila);

        const desc=document.createElement("div"); desc.className="srv-desc";
        const partesDesc=[];
        if(s.descripcion&&s.descripcion!==s.etiqueta)partesDesc.push(s.descripcion);
        if(s.tipo_inicio)partesDesc.push(TR("inicio")+s.tipo_inicio);
        if(s.nota)partesDesc.push(srvNota(s));
        desc.textContent=partesDesc.join(" \u00b7 ")||TR("servicio_del_sistema_windows");
        info.appendChild(desc);

        const btnR=document.createElement("button"); btnR.type="button";
        btnR.className="btn btn-mini";
        btnR.dataset.servicio=s.nombre;
        const bloqueado=(s.reiniciable===false)||(datos.admin===false)||!!SISTEMA.ocupadoServicio;
        btnR.disabled=bloqueado;
        if(s.reiniciable===false){
          btnR.textContent=TR("protegido");
          btnR.title=srvNota(s)||TR("windows_protege_el_reinicio_directo_de_este_serv");
        }else{
          btnR.textContent=SISTEMA.ocupadoServicio===s.nombre?TR("reiniciando"):TR("reiniciar");
          if(datos.admin===false)btnR.title=TR("requiere_ejecutar_dstforge_como_administrador");
          btnR.addEventListener("click",()=>ejecutarReiniciarServicio(s.nombre,s.etiqueta,btnR));
        }
        fila.appendChild(info); fila.appendChild(btnR);
        lista.appendChild(fila);
      }
      t.appendChild(lista);
    }
  }
  cont.appendChild(t);
}

function renderSistema(){
  const cont=$("contenido");
  // Orden de tarjetas (v1.7.x): permisos → diagnóstico → discos S.M.A.R.T. →
  // WinSAT → procesos/RAM → reporte → errores → rescate → inicio → servicios
  // → mantenimiento SFC/DISM.
  renderElevacionCard(cont);
  renderDiagCard(cont);
  renderSistemaDiscos(cont);
  cont.appendChild(renderWinSATCard());
  renderProcesosCard(cont);
  renderReporteCard(cont);
  renderErroresCard(cont);
  renderRescateCard(cont);
  renderGamingCard(cont);
  renderSistemaInicio(cont);
  renderSistemaTareas(cont);
  renderServiciosCard(cont);
  cont.appendChild(renderMantCard());
  // Carga diferida: solo si aún no se han cargado (evita repetir peticiones al
  // re-renderizar tras una acción). Los errores se guardan en el propio estado,
  // así que no producen bucles de reintento.
  if(!SISTEMA.diag&&!SISTEMA.cargandoDiag)cargarDiagnostico();
  if(!SISTEMA.inicio&&!SISTEMA.cargandoInicio)cargarInicio();
  if(!SISTEMA.tareas&&!SISTEMA.cargandoTareas)cargarTareas();
  if(!SISTEMA.discos&&!SISTEMA.cargandoDiscos)cargarDiscos();
  if(!SISTEMA.info&&!SISTEMA.cargandoInfo)cargarInfo();
  if(!SISTEMA.winsat&&!SISTEMA.cargandoWinsat)cargarWinSAT();
  if(!SISTEMA.gaming&&!SISTEMA.cargandoGaming)cargarGaming();
  // Si el estado conocido dice que hay tarea activa pero el polling no corre
  // (p. ej. se detuvo por un fallo de red), se retoma automáticamente.
  if(SISTEMA.mant&&SISTEMA.mant.activo&&!SISTEMA.pollTimer)iniciarPollMant();
  if(SISTEMA.winsatTarea&&SISTEMA.winsatTarea.activo&&!SISTEMA.winsatPollTimer)iniciarPollWinSAT();
}
// Al abrir la pestaña «Sistema»: carga inicial de diagnóstico/inicio/discos/
// procesos/servicios si falta y consulta del estado real de mantenimiento.
function alAbrirSistema(){
  if(!SISTEMA.diag&&!SISTEMA.cargandoDiag)cargarDiagnostico();
  if(!SISTEMA.inicio&&!SISTEMA.cargandoInicio)cargarInicio();
  if(!SISTEMA.tareas&&!SISTEMA.cargandoTareas)cargarTareas();
  if(!SISTEMA.discos&&!SISTEMA.cargandoDiscos)cargarDiscos();
  if(!SISTEMA.procesos&&!SISTEMA.cargandoProcesos)cargarProcesos(true);
  if(!SISTEMA.servicios&&!SISTEMA.cargandoServicios)cargarServicios();
  if(!SISTEMA.info&&!SISTEMA.cargandoInfo)cargarInfo();
  consultarMantEstado();
  if(!SISTEMA.winsat&&!SISTEMA.cargandoWinsat)cargarWinSAT();
  else consultarWinSATEstado();
  if(!SISTEMA.gaming&&!SISTEMA.cargandoGaming)cargarGaming();
}
// ---- Elevación UAC opcional (v1.6.0) ----------------------------------------
// Tarjeta discreta que SOLO aparece cuando GET /api/info indica que el proceso
// NO se ejecuta como administrador (inf.admin === false). El botón pide
// confirmación y llama a POST /api/sistema/elevar: el servidor relanza DSTForge
// elevado con ShellExecuteW("runas"); si el usuario cancela el aviso de UAC
// Windows, la respuesta lleva relanzado=false y la app sigue funcionando.
function renderElevacionCard(cont){
  const inf=SISTEMA.info;
  if(!inf||inf.admin!==false)return;
  const t=document.createElement("section");
  t.className="tarjeta elevacion-tarjeta"; t.id="tarjetaElevar";
  let h='<div class="sistema-cab"><div class="sistema-cab-izq"><h2>' + TR("admin_perm_title") + '</h2></div>'+
    '<div class="sistema-cab-der"><button class="btn btn-mini" id="btnElevar"'+(SISTEMA.elevando?" disabled":"")+">" + TR("reiniciar_admin_btn") + "</button></div></div>"+
    '<div class="subtitulo" style="margin:6px 0 0">' + TR("admin_std_note") + '</div>';
  if(SISTEMA.msgElevar&&SISTEMA.msgElevar.mensaje){
    h+='<div class="sistema-estado'+(SISTEMA.msgElevar.ok?"":" error")+'" style="margin-top:8px">'+esc(SISTEMA.msgElevar.mensaje)+"</div>";
  }
  t.innerHTML=h;
  cont.appendChild(t);
  const b=$("btnElevar");
  if(b)b.addEventListener("click",elevarSistema);
}
async function elevarSistema(){
  if(SISTEMA.elevando)return;
  const pregunta=TR("reiniciar_dstforge_como_administrador_se_abrira_el");
  const seguro=(!window.confirm)||window.confirm(pregunta);
  if(!seguro)return;
  SISTEMA.elevando=true; SISTEMA.msgElevar=null; renderTabs();
  try{
    SISTEMA.msgElevar=await api("/api/sistema/elevar",{});
  }catch(err){
    SISTEMA.msgElevar={ok:false,mensaje:String(err&&err.message?err.message:err)};
  }finally{ SISTEMA.elevando=false; renderTabs(); }
}
// v2.0.x: el estado de administrador lo pinta el FRONTEND (el servidor ya no
// inyecta «Modo administrador» en el HTML): GET /api/info devuelve
// admin/es_admin (TokenElevation unificado). es_admin===true → insignia
// compacta «Administrador» (solo lectura); es_admin===false → botón clicable
// «Modo administrador» que relanza DSTForge elevado (POST /api/sistema/elevar).
function pintarAdminTopbar(){
  const z=$("topbarAdmin");
  if(!z)return;
  const inf=SISTEMA.info;
  const admin=(inf&&inf.es_admin!=null)?inf.es_admin:(inf?inf.admin:null);
  z.innerHTML="";
  if(admin==null)return; // sin dato de permisos: no se pinta nada
  if(admin===true){
    const b=document.createElement("span");
    b.className="badge badge-admin-on";
    b.title=t("admin_badge_tip");
    b.textContent=t("admin_badge");
    z.appendChild(b);
  }else{
    const b=document.createElement("button");
    b.type="button";
    b.className="btn btn-mini badge-admin-off";
    b.title=t("modo_administrador_tip");
    b.textContent=t("modo_administrador");
    b.addEventListener("click",elevarSistema);
    z.appendChild(b);
  }
}
async function cargarInfo(){
  SISTEMA.cargandoInfo=true;
  try{ SISTEMA.info=await apiGet("/api/info",10000); }
  catch(e){ SISTEMA.info={admin:null}; } // sin dato de permisos: no se muestra el botón
  finally{ SISTEMA.cargandoInfo=false; pintarAdminTopbar(); renderTabs(); }
}
// ---- Sección 1: Programas al iniciar Windows -------------------------------
async function cargarInicio(){
  SISTEMA.cargandoInicio=true; renderTabs();
  try{
    SISTEMA.inicio=await apiGet("/api/sistema/inicio");
  }catch(err){
    SISTEMA.inicio={ok:false,error:String(err&&err.message?err.message:err)};
  }finally{ SISTEMA.cargandoInicio=false; renderTabs(); }
}
function datosInicioVisibles(){
  const inc=SISTEMA.inicio;
  if(!inc||!inc.ok)return [];
  const f=SISTEMA.filtro;
  const fo=SISTEMA.filtroOrigen||"todos";
  return (inc.entradas||[]).filter(e=>{
    // Filtro rápido por origen (Registro | Carpetas | Tareas).
    if(fo!=="todos"&&String(e.origen||"registro")!==fo)return false;
    return !f||String(e.nombre||"").toLowerCase().includes(f)||String(e.comando||"").toLowerCase().includes(f);
  });
}
function contadorInicio(inc){
  if(!inc||!inc.ok)return "\u2014";
  const vis=datosInicioVisibles();
  const act=vis.filter(e=>e.estado==="activo").length;
  const des=vis.filter(e=>e.estado==="deshabilitado").length;
  let txt=TRP("inicio_contador_act",act,{n:act})+TRP("inicio_contador_des",des,{n:des});
  const total=(inc.entradas||[]).length;
  if(SISTEMA.filtro&&vis.length!==total)txt+=" \u00b7 "+vis.length+TR("of_sep")+total;
  return txt;
}
// Origen de la entrada de inicio: badge de la columna «Origen» y filtro
// rápido. «registro» es el valor por defecto (respalda entradas antiguas).
const INICIO_ORIGENES={
  registro:{k:"registro",t:"entrada_de_las_claves_run_del_registro_hkcu_hklm",cls:"badge-origen-registro"},
  carpeta:{k:"carpeta_2",t:"archivo_o_acceso_directo_en_la_carpeta_de_inicio",cls:"badge-origen-carpeta"},
  tarea:{k:"tarea",t:"tarea_del_programador_de_tareas_con_disparador_a",cls:"badge-origen-tarea"}
};
function badgeOrigenInicio(e){
  const o=String((e&&e.origen)||"registro");
  const info=INICIO_ORIGENES[o]||INICIO_ORIGENES.registro;
  return '<span class="badge '+info.cls+'" title="'+esc(TR(info.t))+'">'+esc(TR(info.k))+"</span>";
}
function filaInicioHtml(e){
  const activo=e.estado==="activo";
  const ocupado=SISTEMA.ocupadoInicioId===e.id;
  const badgeAmbito=e.ambito==="Sistema"?'<span class="badge badge-info" title="' + esc(TR("ambito_sistema_tip")) + '">' + esc(TR("ambito_sistema")) + '</span>':'<span class="badge badge-muted" title="' + esc(TR("ambito_usuario_tip")) + '">' + esc(TR("ambito_usuario")) + '</span>';
  const badgeEstado=activo?'<span class="badge badge-ok">'+esc(TR("inicio_activo"))+"</span>":'<span class="badge badge-warn">'+esc(TR("inicio_deshabilitado"))+"</span>";
  return "<tr>"+
    '<td class="td-programa">'+esc(e.nombre)+"</td>"+
    "<td>"+badgeAmbito+"</td>"+
    "<td>"+badgeOrigenInicio(e)+"</td>"+
    '<td class="td-comando" title="'+esc(e.comando)+'">'+esc(e.comando)+"</td>"+
    "<td>"+badgeEstado+"</td>"+
    '<td class="td-accion"><button class="btn btn-mini" data-inicio-id="'+esc(e.id)+'" data-inicio-nombre="'+esc(e.nombre)+'" data-inicio-ambito="'+esc(e.ambito)+'" data-inicio-origen="'+esc(e.origen||"registro")+'" data-inicio-estado="'+esc(e.estado)+'"'+(ocupado?" disabled":"")+">"+(ocupado?TR("aplicando"):(activo?TR("inicio_deshabilitar"):TR("inicio_habilitar")))+"</button></td>"+
    "</tr>";
}
// Repinta SOLO el <tbody> y el contador (el buscador conserva el foco).
function actualizarTbodyInicio(){
  const tbody=$("inicioTbody"); if(!tbody)return;
  const vis=datosInicioVisibles();
  if(!vis.length){
    tbody.innerHTML='<tr><td colspan="6" class="td-vacio">'+(SISTEMA.filtro||SISTEMA.filtroOrigen!=="todos"?TR("ningun_resultado_para_ese_filtro"):TR("no_hay_entradas_de_inicio_automaticas"))+"</td></tr>";
  }else{
    tbody.innerHTML=vis.map(filaInicioHtml).join("");
  }
  const cont=$("inicioContador"); if(cont)cont.textContent=contadorInicio(SISTEMA.inicio);
}
function renderSistemaInicio(cont){
  const inc=SISTEMA.inicio;
  const fo=SISTEMA.filtroOrigen||"todos";
  const t=document.createElement("section");
  t.className="tarjeta solo-avanzado"; t.id="tarjetaInicio";
  // Filtro rápido por origen: solo repinta el <tbody> y activa el chip,
  // así el buscador conserva el foco mientras se escribe.
  let chips='<div class="sistema-filtros" id="inicioFiltros">';
  for(const [valor,etiqueta] of [["todos",TR("todos")],["registro",TR("registro")],["carpeta",TR("carpetas")],["tarea",TR("filtro_tareas")]]){
    chips+='<button type="button" class="filtro-chip'+(fo===valor?" activo":"")+'" data-origen="'+valor+'">'+etiqueta+"</button>";
  }
  chips+="</div>";
  let h='<div class="sistema-cab"><div class="sistema-cab-izq"><h2>' + TR("inicio_title") + '</h2>'+
    '<span class="sistema-contador" id="inicioContador">'+esc(contadorInicio(inc))+"</span></div>"+
    '<div class="sistema-cab-der">'+chips+
    '<input type="text" id="inicioBuscador" placeholder="' + esc(TR("inicio_buscar_ph")) + '" value="'+esc(SISTEMA.filtro)+'">'+
    '<button class="btn btn-mini" id="inicioActualizar">' + TR("gaming_btn") + '</button></div></div>';
  if(inc&&inc.ok&&inc.admin===false){
    h+='<div class="sistema-aviso">' + TR("inicio_admin_note") + '</div>';
  }
  if(SISTEMA.msgInicio){
    h+='<div class="sistema-estado'+(SISTEMA.msgInicio.charAt(0)==="\u26a0"?" error":"")+'">'+esc(SISTEMA.msgInicio)+"</div>";
  }
  h+='<table class="tabla-sistema"><thead><tr><th>' + TR("programa_th") + '</th><th>' + TR("ambito_th") + '</th><th>' + TR("origen_th") + '</th><th>' + TR("comando_th") + '</th><th>' + TR("estado_th") + '</th><th class="th-accion">' + TR("accion_th") + '</th></tr></thead><tbody id="inicioTbody"></tbody></table>';
  t.innerHTML=h;
  cont.appendChild(t);
  const tbody=$("inicioTbody");
  if(SISTEMA.cargandoInicio){
    tbody.innerHTML='<tr><td colspan="6" class="td-vacio">' + TR("inicio_loading") + '</td></tr>';
  }else if(!inc||!inc.ok){
    tbody.innerHTML='<tr><td colspan="6" class="td-vacio">'+esc(!inc?TR("sin_datos_del_gestor_de_inicio"):TR("no_se_pudo_leer_el_inicio_automatico")+(inc.error||TR("error_desconocido")))+"</td></tr>";
  }else{
    actualizarTbodyInicio();
  }
  $("inicioBuscador").addEventListener("input",()=>{ SISTEMA.filtro=$("inicioBuscador").value.trim().toLowerCase(); actualizarTbodyInicio(); });
  $("inicioActualizar").addEventListener("click",()=>{ SISTEMA.msgInicio=null; cargarInicio(); });
  // Chips del filtro por origen: actualizan SOLO el <tbody> y la clase
  // «activo» del chip (sin repintar la tarjeta: el foco del buscador se
  // conserva intacto).
  document.querySelectorAll("#inicioFiltros .filtro-chip").forEach(ch=>{
    ch.addEventListener("click",()=>{
      SISTEMA.filtroOrigen=ch.dataset.origen||"todos";
      document.querySelectorAll("#inicioFiltros .filtro-chip").forEach(c=>c.classList.toggle("activo",c===ch));
      actualizarTbodyInicio();
    });
  });
  // Delegación de eventos: los botones se enlazan por data-id, sin onclick en línea.
  tbody.addEventListener("click",ev=>{
    const btn=ev.target.closest("button[data-inicio-id]");
    if(!btn||btn.disabled)return;
    toggleInicio(btn,btn.dataset.inicioId,btn.dataset.inicioNombre,btn.dataset.inicioAmbito,btn.dataset.inicioEstado,btn.dataset.inicioOrigen);
  });
}
async function toggleInicio(btn,id,nombre,ambito,estado,origen){
  const accion=estado==="activo"?"deshabilitar":"habilitar";
  origen=String(origen||"registro");
  if(accion==="deshabilitar"){
    if(origen==="tarea"){
      // Las tareas del Programador de tareas piden confirmación explícita
      // (aunque su ámbito sea «Usuario»): deshabilitarlas evita que se
      // ejecuten al iniciar sesión. La acción es reversible.
      if(!window.confirm(
        TR("quote_open")+nombre+TR("es_una_tarea_del_programador_de_tareas_con_dispa")+
        TR("la_accion_es_reversible_dstforge_registra_el_cambi")+
        TR("deshabilitar_de_todos_modos")))return;
    }else if(ambito==="Sistema"){
      if(!window.confirm(
        TR("quote_open")+nombre+TR("es_una_entrada_del_ambito_sistema_hklm_afecta_al")+
        TR("dstforge_guarda_un_respaldo_exacto_en_dstforge_start")+
        TR("deshabilitar_de_todos_modos")))return;
    }
  }
  SISTEMA.ocupadoInicioId=id;
  btn.disabled=true;
  btn.textContent=accion==="deshabilitar"?TR("deshabilitando"):TR("habilitando");
  try{
    const r=await api("/api/sistema/inicio/toggle",{accion,id,nombre,ambito,origen});
    SISTEMA.msgInicio=(r.ok?"\u2713 ":TR("k"))+(r.mensaje||r.error||"");
    SISTEMA.ocupadoInicioId=null;
    await cargarInicio(); // recarga la lista con el estado real del sistema
  }catch(err){
    SISTEMA.msgInicio=TR("error")+(err&&err.message?err.message:String(err));
    SISTEMA.ocupadoInicioId=null;
    renderTabs();
  }
}
// ---- Sección 1b: Programador de tareas (v2.4) --------------------------------
// Misma estructura visual que «Programas al iniciar Windows»: buscador por
// nombre/autor, filtro Solo activas / Todas, checkbox «Mostrar tareas de
// Windows (solo lectura)» y respaldo reversible en dstforge_tareas_backup.json.
// Las tareas \Microsoft\Windows\ salen con badge «Sistema» y botón de solo
// lectura (el backend además las bloquea con 403 ante cualquier toggle).
async function cargarTareas(incluirSistema){
  SISTEMA.cargandoTareas=true; renderTabs();
  try{
    SISTEMA.tareas=await apiGet("/api/sistema/tareas"+(incluirSistema?"?incluir_sistema=1":""),25000);
  }catch(err){
    SISTEMA.tareas={ok:false,error:String(err&&err.message?err.message:err)};
  }finally{ SISTEMA.cargandoTareas=false; renderTabs(); }
}
function datosTareasVisibles(){
  const tc=SISTEMA.tareas;
  if(!tc||!tc.ok)return [];
  const f=SISTEMA.filtroTareas;
  return (tc.tareas||[]).filter(x=>{
    if(SISTEMA.soloActivasTareas&&!x.habilitada)return false;
    if(!f)return true;
    return String(x.nombre||"").toLowerCase().includes(f)||String(x.autor||"").toLowerCase().includes(f);
  });
}
function contadorTareas(){
  const tc=SISTEMA.tareas;
  if(!tc||!tc.ok)return "\u2014";
  const vis=datosTareasVisibles();
  let txt=vis.length+" "+TRP("tareas_contador",vis.length,{n:vis.length});
  const total=(tc.tareas||[]).length;
  if(vis.length!==total)txt+=" \u00b7 "+vis.length+TR("of_sep")+total;
  return txt;
}
function badgeEstadoTarea(x){
  const st=String(x.estado||"");
  if(st==="Ready")return '<span class="badge badge-ok">'+esc(TR("tareas_estado_ready"))+"</span>";
  if(st==="Running")return '<span class="badge badge-info">'+esc(TR("tareas_estado_running"))+"</span>";
  if(st.toLowerCase()==="disabled")return '<span class="badge badge-warn">'+esc(TR("tareas_estado_disabled"))+"</span>";
  return '<span class="badge badge-muted">'+esc(st||"\u2014")+"</span>";
}
function filaTareaHtml(x){
  const ocupado=SISTEMA.ocupadoTareaId===x.id_completo;
  const badgeSis=x.es_sistema?' <span class="badge badge-info" title="'+esc(TR("tareas_sistema_tip"))+'">'+esc(TR("ambito_sistema"))+"</span>":"";
  const badgeAdm=(!x.es_sistema&&x.requiere_admin)?' <span class="badge badge-warn" title="'+esc(TR("tareas_admin_tip"))+'">'+esc(TR("modo_administrador"))+"</span>":"";
  const res=Number(x.ultimo_resultado||0);
  let tipRes=TR("tareas_resultado_th");
  if(res===267009)tipRes=TR("tareas_resultado_ejec_tip");
  else if(res===267011)tipRes=TR("tareas_resultado_pendiente_tip");
  const badgeRes=res===0
    ?'<span class="badge badge-ok" title="'+esc(TR("tareas_resultado_ok_tip"))+'">0</span>'
    :'<span class="badge badge-warn" title="'+esc(tipRes)+'">'+res+"</span>";
  const hab=x.habilitada!==false;
  // Tareas de \Microsoft\Windows\: botón deshabilitado «Solo lectura».
  const btn=x.es_sistema
    ?'<button class="btn btn-mini" disabled>'+esc(TR("tareas_solo_lectura"))+"</button>"
    :'<button class="btn btn-mini" data-tarea-id="'+esc(x.id_completo)+'" data-tarea-ruta="'+esc(x.ruta)+'" data-tarea-nombre="'+esc(x.nombre)+'" data-tarea-hab="'+(hab?"1":"0")+'"'+(ocupado?" disabled":"")+">"+(ocupado?TR("aplicando"):(hab?TR("tareas_deshabilitar"):TR("tareas_habilitar")))+"</button>";
  return "<tr>"+
    '<td class="td-programa">'+esc(x.nombre)+badgeSis+badgeAdm+"</td>"+
    '<td class="td-comando" title="'+esc(x.ruta)+'">'+esc(x.ruta)+"</td>"+
    "<td>"+badgeEstadoTarea(x)+"</td>"+
    "<td>"+esc(x.autor||"\u2014")+"</td>"+
    "<td>"+esc(x.ultima_ejecucion||"\u2014")+"</td>"+
    "<td>"+badgeRes+"</td>"+
    '<td class="td-accion">'+btn+"</td>"+
    "</tr>";
}
// Repinta SOLO el <tbody> y el contador (el buscador conserva el foco).
function actualizarTbodyTareas(){
  const tbody=$("tareasTbody"); if(!tbody)return;
  const vis=datosTareasVisibles();
  if(!vis.length){
    tbody.innerHTML='<tr><td colspan="7" class="td-vacio">'+(SISTEMA.filtroTareas||SISTEMA.soloActivasTareas?TR("tareas_empty"):TR("tareas_no_data"))+"</td></tr>";
  }else{
    tbody.innerHTML=vis.map(filaTareaHtml).join("");
  }
  const cont=$("tareasContador"); if(cont)cont.textContent=contadorTareas();
}
function renderSistemaTareas(cont){
  const tc=SISTEMA.tareas;
  const so=SISTEMA.soloActivasTareas;
  const t=document.createElement("section");
  t.className="tarjeta solo-avanzado"; t.id="tarjetaTareas";
  let h='<div class="sistema-cab"><div class="sistema-cab-izq"><h2>' + TR("tareas_title") + '</h2>'+
    '<span class="sistema-contador" id="tareasContador">'+esc(contadorTareas())+"</span></div>"+
    '<div class="sistema-cab-der">'+
    '<div class="sistema-filtros" id="tareasFiltros">'+
    '<button type="button" class="filtro-chip'+(so?" activo":"")+'" data-activas="1">'+esc(TR("tareas_solo_activas"))+"</button>"+
    '<button type="button" class="filtro-chip'+(so?"":" activo")+'" data-activas="0">'+esc(TR("tareas_todas"))+"</button>"+
    "</div>"+
    '<label class="tareas-mostrar-windows"><input type="checkbox" id="tareasMostrarWindows"'+(SISTEMA.mostrarWindowsTareas?" checked":"")+"> "+esc(TR("tareas_mostrar_windows"))+"</label>"+
    '<input type="text" id="tareasBuscador" placeholder="' + esc(TR("tareas_buscar_ph")) + '" value="'+esc(SISTEMA.filtroTareas)+'">'+
    '<button class="btn btn-mini" id="tareasActualizar">' + TR("tareas_actualizar") + "</button></div></div>";
  if(tc&&tc.ok&&tc.admin===false){
    h+='<div class="sistema-aviso">' + TR("tareas_admin_note") + '</div>';
  }
  if(SISTEMA.msgTareas){
    h+='<div class="sistema-estado'+(SISTEMA.msgTareas.charAt(0)==="\u26a0"?" error":"")+'">'+esc(SISTEMA.msgTareas)+"</div>";
  }
  h+='<table class="tabla-sistema"><thead><tr><th>' + TR("tareas_nombre_th") + '</th><th>' + TR("tareas_ruta_th") + '</th><th>' + TR("estado_th") + '</th><th>' + TR("tareas_autor_th") + '</th><th>' + TR("tareas_ultima_ejec_th") + '</th><th>' + TR("tareas_resultado_th") + '</th><th class="th-accion">' + TR("accion_th") + '</th></tr></thead><tbody id="tareasTbody"></tbody></table>';
  t.innerHTML=h;
  cont.appendChild(t);
  const tbody=$("tareasTbody");
  if(SISTEMA.cargandoTareas){
    tbody.innerHTML='<tr><td colspan="7" class="td-vacio">' + TR("tareas_loading") + '</td></tr>';
  }else if(!tc||!tc.ok){
    tbody.innerHTML='<tr><td colspan="7" class="td-vacio">'+esc(TR("tareas_err"))+(tc&&tc.error?esc(tc.error):"")+"</td></tr>";
  }else{
    actualizarTbodyTareas();
  }
  $("tareasBuscador").addEventListener("input",()=>{ SISTEMA.filtroTareas=$("tareasBuscador").value.trim().toLowerCase(); actualizarTbodyTareas(); });
  $("tareasActualizar").addEventListener("click",()=>{ SISTEMA.msgTareas=null; cargarTareas(SISTEMA.mostrarWindowsTareas); });
  $("tareasMostrarWindows").addEventListener("change",ev=>{ SISTEMA.mostrarWindowsTareas=ev.target.checked; SISTEMA.msgTareas=null; cargarTareas(SISTEMA.mostrarWindowsTareas); });
  // Chips Solo activas / Todas: actualizan SOLO el <tbody> y la clase
  // «activo» del chip (el foco del buscador se conserva intacto).
  document.querySelectorAll("#tareasFiltros .filtro-chip").forEach(ch=>{
    ch.addEventListener("click",()=>{
      SISTEMA.soloActivasTareas=ch.dataset.activas==="1";
      document.querySelectorAll("#tareasFiltros .filtro-chip").forEach(c=>c.classList.toggle("activo",c===ch));
      actualizarTbodyTareas();
    });
  });
  // Delegación de eventos: los botones se enlazan por data-id, sin onclick en línea.
  tbody.addEventListener("click",ev=>{
    const btn=ev.target.closest("button[data-tarea-id]");
    if(!btn||btn.disabled)return;
    toggleTarea(btn,btn.dataset.tareaId,btn.dataset.tareaRuta,btn.dataset.tareaNombre,btn.dataset.tareaHab);
  });
}
async function toggleTarea(btn,idCompleto,ruta,nombre,habilitada){
  const habilitar=habilitada!=="1";
  if(!habilitar){
    // Confirmación explícita antes de deshabilitar: el respaldo previo se
    // guarda en dstforge_tareas_backup.json (cambio 100% reversible).
    if(!window.confirm(TR("tareas_confirm_des",{n:nombre,r:ruta,f:"dstforge_tareas_backup.json"})))return;
  }
  SISTEMA.ocupadoTareaId=idCompleto;
  btn.disabled=true;
  btn.textContent=TR("aplicando");
  try{
    const r=await api("/api/sistema/tareas/toggle",{ruta,nombre,habilitar});
    SISTEMA.msgTareas=(r.ok?"\u2713 ":TR("k"))+(r.mensaje||r.error||"");
    SISTEMA.ocupadoTareaId=null;
    await cargarTareas(SISTEMA.mostrarWindowsTareas); // recarga con el estado real
  }catch(err){
    // 403 requiere_admin → aviso claro de elevación (mensajeError403);
    // 403 tarea_sistema / otros → mensaje del backend tal cual.
    SISTEMA.msgTareas=err&&err.status===403&&err.datos?mensajeError403(err):TR("k")+(err&&err.message?err.message:String(err));
    SISTEMA.ocupadoTareaId=null;
    renderTabs();
  }
}
// ---- Sección 2: Salud de discos físicos --------------------------------------
async function cargarDiscos(){
  SISTEMA.cargandoDiscos=true; renderTabs();
  try{
    SISTEMA.discos=await apiGet("/api/sistema/discos");
    if(SISTEMA.discos&&SISTEMA.discos.ok&&Array.isArray(SISTEMA.discos.discos)){
      SMART_RESUMEN=SISTEMA.discos.discos;
    }
  }catch(err){
    SISTEMA.discos={ok:false,error:String(err&&err.message?err.message:err)};
  }finally{ SISTEMA.cargandoDiscos=false; renderTabs(); }
}
function discoCardHtml(d){
  const saludRaw=String(d.salud==null?"":d.salud).trim();
  const saludLow=saludRaw.toLowerCase();
  let cls="badge-muted",etiq=saludRaw||TR("estado_desconocido");
  if(saludLow==="healthy"){cls="badge-ok";etiq=TR("salud_healthy");}
  else if(saludLow==="warning"){cls="badge-warn";etiq=TR("salud_warning");}
  else if(saludLow==="unhealthy"){cls="badge-err";etiq=TR("salud_unhealthy");}
  const cap=d.bytes!=null?fmtBytes(d.bytes):(d.gb!=null?Number(d.gb).toFixed(1)+" GB":"\u2014");
  const tipo=String(d.tipo==null?"":d.tipo).trim();
  const bus=String(d.bus==null?"":d.bus).trim();
  const letrasArr=Array.isArray(d.letras)?d.letras.filter(Boolean):[];
  const meta=[tipo,bus&&bus.toLowerCase()!==tipo.toLowerCase()?bus:"",cap,letrasArr.length?TR("drv_unidades_pref")+letrasArr.join(", "):""].filter(Boolean).join(" \u00b7 ");
  const hayErrL=_numValido(d.errores_lectura),hayErrE=_numValido(d.errores_escritura);
  // Ambos contadores null -> «—»; con al menos uno válido (incluido 0) se
  // muestran ambos lados, usando «—» en el que falte (p. ej. «0 / —»).
  const errores=(!hayErrL&&!hayErrE)?"\u2014":fmtEntero(d.errores_lectura)+" / "+fmtEntero(d.errores_escritura);
  // Métricas exclusivas del lector NVMe nativo: las filas solo se pintan
  // cuando el dato existe (sin sufijos sueltos ni «—» de relleno).
  const filas=[[TR("smart_temperatura"),fmtSmartVal(d.temperatura_c," \u00b0C")],
               [TR("smart_desgaste"),fmtSmartVal(d.desgaste_pct," %")]];
  if(_numValido(d.vida_util_pct))filas.push([TR("vida_util"),fmtSmartVal(d.vida_util_pct," %")]);
  if(_numValido(d.repuesto_disponible_pct))filas.push([TR("smart_reserva"),fmtSmartVal(d.repuesto_disponible_pct," %")]);
  filas.push([TR("smart_horas"),fmtHoras(d.horas_encendido)]);
  if(_numValido(d.tbw_tb))filas.push([TR("datos_escritos"),fmtTb(d.tbw_tb)]);
  if(_numValido(d.tbr_tb))filas.push([TR("smart_lecturas"),fmtTb(d.tbr_tb)]);
  if(_numValido(d.ciclos_encendido))filas.push([TR("smart_ciclos"),fmtEntero(d.ciclos_encendido)]);
  filas.push([TR("smart_errores_rw"),errores]);
  if(_numValido(d.errores_medios))filas.push([TR("smart_errores_medios"),fmtEntero(d.errores_medios)]);
  if(_numValido(d.tiempo_temp_aviso_min)&&Number(d.tiempo_temp_aviso_min)>0){
    filas.push([TR("smart_temp_aviso"),fmtEntero(d.tiempo_temp_aviso_min)+" min"]);
  }
  if(_numValido(d.tiempo_temp_critica_min)&&Number(d.tiempo_temp_critica_min)>0){
    filas.push([TR("tiempo_temp_critica"),fmtEntero(d.tiempo_temp_critica_min)+" min"]);
  }
  const critWarn=_numValido(d.critical_warning)&&Number(d.critical_warning)>0;
  const alertaHtml=critWarn?'<div class="disco-alerta-crit">' + TR("discos_crit_alert")+Number(d.critical_warning).toString(16).toUpperCase().padStart(2,"0")+TR("discos_crit_tail"):"";
  // Etiqueta tenue con el origen de las métricas (NVMe IOCTL / Mixto /
  // Windows CIM) cuando el backend lo informa.
  const fuente=String(d.fuente_smart==null?"":d.fuente_smart).trim();
  return '<div class="disco-card">'+
    '<div class="disco-card-modelo" title="'+esc(d.modelo)+'">'+esc(d.modelo)+"</div>"+
    '<div class="disco-card-meta">'+esc(meta)+"</div>"+
    '<div class="disco-card-salud"><span class="badge '+cls+'">'+esc(etiq)+"</span>"+
      (fuente?'<span class="disco-fuente" title="' + esc(TR("discos_smart_src_tip")) + '">'+esc(fuente)+"</span>":"")+
      (d.operativo?'<span class="disco-card-ops">' + TR("discos_operativo")+esc(d.operativo)+"</span>":"")+
    "</div>"+
    alertaHtml+
    '<div class="disco-smart">'+filas.map(f=>'<div class="disco-smart-fila"><span class="disco-smart-lbl">'+esc(f[0])+'</span><span class="disco-smart-val">'+esc(f[1])+"</span></div>").join("")+"</div>"+
    "</div>";
}
// ¿Trae algún sensor SMART con dato real? (0 cuenta como dato disponible.)
function discoTraeSmart(d){
  return _numValido(d.temperatura_c)||_numValido(d.desgaste_pct)||_numValido(d.vida_util_pct)||_numValido(d.horas_encendido)||_numValido(d.errores_lectura)||_numValido(d.errores_escritura)||_numValido(d.repuesto_disponible_pct)||_numValido(d.tbw_tb)||_numValido(d.tbr_tb)||_numValido(d.ciclos_encendido)||_numValido(d.errores_medios)||_numValido(d.critical_warning);
}
// Nota tenue de la tarjeta de discos: SOLO cuando el backend indica
// admin===false y ningún disco trajo métricas SMART (lectura de sensores que
// exige elevación). Con privilegios de administrador no se muestra nada.
function notaSmartAdminHtml(d){
  const discs=(d&&d.ok&&d.discos)||[];
  if(!d||!d.ok||d.admin!==false||!discs.length||discs.some(discoTraeSmart))return "";
  return '<div class="disco-nota">' + TR("discos_smart_nodata") + '</div>';
}
function renderSistemaDiscos(cont){
  const d=SISTEMA.discos;
  const t=document.createElement("section");
  t.className="tarjeta"; t.id="tarjetaDiscos";
  let h='<div class="sistema-cab"><div class="sistema-cab-izq"><h2>' + TR("discos_title") + '</h2></div>'+
    '<div class="sistema-cab-der"><button class="btn btn-mini" id="discosActualizar">' + TR("gaming_btn") + '</button></div></div>';
  if(SISTEMA.msgDiscos){
    h+='<div class="sistema-estado error">'+esc(SISTEMA.msgDiscos)+"</div>";
  }
  h+=notaSmartAdminHtml(d);
  h+='<div class="discos-grid" id="discosGrid"></div>';
  t.innerHTML=h;
  cont.appendChild(t);
  const grid=$("discosGrid");
  if(SISTEMA.cargandoDiscos){
    grid.innerHTML='<div class="disco-card disco-card-vacio">' + TR("discos_loading") + '</div>';
  }else if(!d){
    grid.innerHTML='<div class="disco-card disco-card-vacio">' + TR("discos_no_data") + '</div>';
  }else if(!d.ok){
    grid.innerHTML='<div class="disco-card disco-card-vacio">' + TR("discos_err")+esc(d.error||TR("error_desconocido"))+"</div>";
  }else if(!(d.discos||[]).length){
    grid.innerHTML='<div class="disco-card disco-card-vacio">' + TR("discos_none") + '</div>';
  }else{
    grid.innerHTML=d.discos.map(discoCardHtml).join("");
  }
  $("discosActualizar").addEventListener("click",()=>{ SISTEMA.msgDiscos=null; cargarDiscos(); });
}
// ---- Sección 3: Mantenimiento y reparación (SFC / DISM) ----------------------
function renderMantCard(){
  const t=document.createElement("section");
  t.className="tarjeta solo-avanzado"; t.id="mantTarjeta";
  const est=SISTEMA.mant;
  const activo=!!(est&&est.activo);
  let h='<div class="sistema-cab"><div class="sistema-cab-izq"><h2>' + TR("mant_title") + '</h2></div></div>';
  if(SISTEMA.inicio&&SISTEMA.inicio.ok&&SISTEMA.inicio.admin===false){
    h+='<div class="sistema-aviso">' + TR("winsxs_admin_note") + '</div>';
  }
  if(SISTEMA.msgMant){
    h+='<div class="sistema-estado'+(SISTEMA.msgMant.charAt(0)==="\u26a0"?" error":"")+'">'+esc(SISTEMA.msgMant)+"</div>";
  }
  h+='<div class="mant-grid">';
  for(const tarea of MANT_TAREAS){
    h+='<div class="mant-card">'+
       '<div class="mant-card-titulo">'+esc(catTxt(tarea,"titulo"))+"</div>"+
       '<div class="mant-card-cmd">'+esc(tarea.cmd)+"</div>"+
       '<div class="mant-card-desc">'+esc(catTxt(tarea,"desc"))+"</div>"+
       '<button class="btn btn-mini mant-card-btn" data-mant-accion="'+esc(tarea.accion)+'"'+(activo?" disabled":"")+">" + TR("run_btn") + "</button>"+
       "</div>";
  }
  h+="</div>";
  if(activo){
    h+='<div class="mant-activo"><span class="mant-pulso"></span><span>' + TR("running_prefix")+esc(mantLabel(est))+'</span><span class="mant-tiempo">'+fmtMmSs(est.transcurrida_s)+"</span></div>";
  }else if(est&&(est.salida||est.error||est.codigo!=null)){
    h+='<div class="mant-resultado"><span class="badge '+(est.ok?"badge-ok":"badge-err")+'">'+(est.ok?TR("completado"):TR("error_2"))+"</span> " + TR("task_label")+esc(mantLabel(est))+TR("task_done_code")+(est.codigo==null?"\u2014":esc(String(est.codigo)))+TR("punto_duracion")+fmtMmSs(est.duracion_s)+"</div>";
  }else if(!est){
    h+='<div class="subtitulo" style="margin:10px 0 0">' + TR("mant_no_data") + '</div>';
  }
  if(est&&est.salida){
    h+='<pre class="salida-sistema" id="mantSalida">'+esc(est.salida)+"</pre>"+
       '<div class="mant-salida-pie"><button class="btn btn-mini" id="mantCopiar">' + TR("copy_out_btn") + '</button></div>';
  }else if(est&&!activo&&est.error){
    h+='<pre class="salida-sistema">'+esc(est.error)+"</pre>";
  }
  t.innerHTML=h;
  t.querySelectorAll("button[data-mant-accion]").forEach(b=>b.addEventListener("click",()=>iniciarMantenimiento(b.dataset.mantAccion,b)));
  // Búsquedas con querySelector sobre la propia tarjeta: en el momento de
  // construir el nodo todavía NO está adjunto al documento, por lo que
  // document.getElementById ("$") devolvería null.
  const bc=t.querySelector("#mantCopiar");
  if(bc)bc.addEventListener("click",async()=>{
    const pre=t.querySelector("#mantSalida"); if(!pre)return;
    try{
      await api("/api/copy_clipboard",{texto:pre.textContent});
      bc.textContent=TR("copiado"); bc.classList.add("copiado");
      setTimeout(()=>{bc.textContent=TR("copiar_salida");bc.classList.remove("copiado");},1200);
    }catch(e){ /* sin portapapeles: el usuario puede copiar a mano del <pre> */ }
  });
  return t;
}
// Reemplaza SOLO la tarjeta de mantenimiento (el polling no repinta Inicio ni
// Discos, y solo actúa mientras la pestaña activa sea la correspondiente).
function reemplazarTarjetaMant(){
  if(TAB==="sistema"){
    const viejo=$("mantTarjeta"); if(viejo)viejo.replaceWith(renderMantCard());
  }
  if(TAB==="limpieza"){
    const viejo=$("winsxsTarjeta"); if(viejo)viejo.replaceWith(renderWinsxsCard());
  }
}
async function consultarMantEstado(){
  try{
    const r=await apiGet("/api/sistema/mantenimiento/estado");
    SISTEMA.mant=r.estado;
    if(SISTEMA.mant&&SISTEMA.mant.activo)iniciarPollMant();
  }catch(err){ /* sin conexión: se conserva el último estado conocido */ }
  reemplazarTarjetaMant();
}
function iniciarPollMant(){
  detenerPollMant(); // nunca deja dos temporizadores superpuestos
  SISTEMA.pollTimer=setInterval(tickMant,2500);
}
function detenerPollMant(){
  if(SISTEMA.pollTimer){ clearInterval(SISTEMA.pollTimer); SISTEMA.pollTimer=null; }
}
async function tickMant(){
  try{
    const r=await apiGet("/api/sistema/mantenimiento/estado");
    SISTEMA.mant=r.estado;
    if(!SISTEMA.mant||!SISTEMA.mant.activo)detenerPollMant(); // tarea terminada
  }catch(err){
    detenerPollMant(); // error de red: se detiene el sondeo
  }
  reemplazarTarjetaMant();
}
async function iniciarMantenimiento(accion,btn){
  if(SISTEMA.pollTimer||(SISTEMA.mant&&SISTEMA.mant.activo))return;
  const tarea=MANT_TAREAS.find(x=>x.accion===accion);
  if(!tarea)return;
  if(tarea.lento&&!window.confirm(
    TR("quote_open")+catTxt(tarea,"titulo")+TR("close_paren_pfx")+tarea.cmd+TR("mant_confirm_tail")+
    TR("no_cierres_dstforge")))return;
  btn.disabled=true; btn.textContent=TR("lanzando");
  try{
    await api("/api/sistema/mantenimiento/iniciar",{accion});
    SISTEMA.msgMant=null;
    // Estado optimista: los 4 botones quedan deshabilitados y aparece el
    // indicador activo hasta que el primer tick del polling confirme.
    SISTEMA.mant={activo:true,accion:accion,etiqueta:tarea.titulo,transcurrida_s:0,salida:"",error:null,codigo:null,ok:null};
    reemplazarTarjetaMant();
    iniciarPollMant();
  }catch(err){
    const msg=String(err&&err.message?err.message:err);
    if(err.status===403)SISTEMA.msgMant=mensajeError403(err);
    else if(err.status===409)SISTEMA.msgMant=TR("k")+msg; // ya hay otra tarea en curso
    else SISTEMA.msgMant=TR("mant_error_iniciar")+msg;
    btn.disabled=false; btn.textContent=TR("ejecutar");
    reemplazarTarjetaMant();
  }
}

// ---- Sección 4: Evaluación de rendimiento de Windows (WinSAT) ---------------
// Lee las puntuaciones guardadas por la última «winsat formal» (CIM
// Win32_WinSAT) y permite lanzar una nueva en segundo plano con polling de
// 3 s mientras corre. Tarjeta visible en Modo Normal y Avanzado (sin
// «solo-avanzado»): es solo lectura salvo el botón de ejecución.
const WIN_SAT_MAX=9.9;
const WIN_SAT_COMPONENTES=[
  ["cpu","winsat_cpu"],
  ["ram","memoria_ram"],
  ["disco","disco_principal"],
  ["graficos","graficos_escritorio"],
  ["juegos_3d","graficos_3d_juegos"],
];
// Color dinámico del medidor y de las barras: rojo <5.0, ámbar 5.0–7.4,
// verde >=7.5 (sin dato: gris discreto).
function winSatColor(v){
  if(!_numValido(v))return "#8b93a1";
  if(Number(v)<5.0)return "#ff453a";
  if(Number(v)<7.5)return "#ff9f0a";
  return "#30d158";
}
// Medidor circular abierto (velocímetro): arco de 270° en SVG puro. El grupo
// rota 135° para que la apertura quede abajo; el dash de 0.75·C dibuja el
// arco y el progreso recorta proporcionalmente promedio/9.9.
function winSatMedidorHtml(promedio){
  const r=48,C=(2*Math.PI*r),arco=0.75*C;
  const num=_numValido(promedio);
  const frac=num?Math.max(0,Math.min(1,Number(promedio)/WIN_SAT_MAX)):0;
  const color=winSatColor(promedio);
  const txt=num?Number(promedio).toFixed(1):"\u2014";
  let h='<svg class="winsat-medidor" viewBox="0 0 120 120" role="img" aria-label="' + esc(TR("winsat_aria")) + '">';
  h+='<g transform="rotate(135 60 60)">';
  h+='<circle cx="60" cy="60" r="'+r+'" fill="none" stroke="rgba(255,255,255,.09)" stroke-width="9" stroke-linecap="round" stroke-dasharray="'+arco.toFixed(2)+' '+C.toFixed(2)+'"/>';
  if(frac>0){
    h+='<circle class="winsat-progreso" cx="60" cy="60" r="'+r+'" fill="none" stroke="'+color+'" stroke-width="9" stroke-linecap="round" stroke-dasharray="'+(arco*frac).toFixed(2)+' '+C.toFixed(2)+'"/>';
  }
  h+='</g>';
  h+='<text class="winsat-valor" x="60" y="60" text-anchor="middle">'+txt+"</text>";
  h+='<text class="winsat-max" x="60" y="76" text-anchor="middle">/ '+WIN_SAT_MAX.toFixed(1)+"</text>";
  return h+"</svg>";
}
function winSatFilaHtml(clave,nombre){
  const p=(SISTEMA.winsat&&SISTEMA.winsat.puntuacion)||null;
  const v=p?p[clave]:null;
  const num=_numValido(v);
  const frac=num?Math.max(0,Math.min(1,Number(v)/WIN_SAT_MAX)):0;
  const color=winSatColor(v);
  const texto=num?Number(v).toFixed(1)+" / "+WIN_SAT_MAX.toFixed(1):"\u2014 / 9.9";
  return '<div class="winsat-fila">'+
    '<div class="winsat-fila-nombre">'+esc(nombre)+"</div>"+
    '<div class="winsat-fila-barra"><div class="winsat-fila-progreso" style="width:'+(frac*100).toFixed(1)+"%;background:"+color+'"></div></div>'+
    '<div class="winsat-fila-num">'+texto+"</div>"+
    "</div>";
}
function renderWinSATCard(){
  const t=document.createElement("section");
  t.className="tarjeta"; t.id="tarjetaWinSAT";
  const r=SISTEMA.winsat;
  const p=(r&&r.puntuacion)||null;
  const tarea=SISTEMA.winsatTarea;
  const activo=!!(tarea&&tarea.activo);
  const previo=tarea&&!activo&&tarea.ok!=null;
  let h='<div class="sistema-cab"><div class="sistema-cab-izq"><h2>' + TR("winsat_title") + '</h2></div>'+
    '<div class="sistema-cab-der">'+
    '<button class="btn btn-mini" id="winSatActualizar"'+(SISTEMA.cargandoWinsat?" disabled":"")+">" + TR("gaming_btn") + "</button>"+
    '<button class="btn btn-mini" id="winSatEjecutar"'+(activo?" disabled":"")+">"+(activo?TR("evaluando"):TR("winsat_eval_now"))+"</button></div></div>";
  h+='<div class="subtitulo" style="margin-bottom:6px">' + TR("winsat_desc") + '</div>';
  if(r&&r.ok&&r.admin===false){
    h+='<div class="sistema-aviso">' + TR("winsat_admin") + '</div>';
  }
  if(SISTEMA.msgWinsat){
    h+='<div class="sistema-estado'+(SISTEMA.msgWinsat.charAt(0)==="\u26a0"?" error":"")+'">'+esc(SISTEMA.msgWinsat)+"</div>";
  }
  h+='<div class="winsat-cuerpo">'+winSatMedidorHtml(p?p.promedio:null)+
     '<div class="winsat-spr">' + TR("winsat_spr")+(p&&_numValido(p.general)?Number(p.general).toFixed(1):"\u2014")+"</div></div>";
  if(SISTEMA.cargandoWinsat){
    h+='<div class="winsat-nota">' + TR("winsat_saving") + '</div>';
  }else if(!r||!r.ok){
    h+='<div class="winsat-nota">'+esc(!r?TR("winsat_no_data"):TR("winsat_err")+(r.error||TR("error_desconocido")))+"</div>";
  }else if(!r.disponible){
    h+='<div class="winsat-nota">' + TR("winsat_no_eval") + '</div>';
  }
  if(activo){
    h+='<div class="mant-activo"><span class="mant-pulso"></span><span>' + TR("winsat_running") + '</span><span class="mant-tiempo">'+fmtMmSs(tarea.transcurrida_s)+"</span></div>";
  }else if(previo){
    h+='<div class="mant-resultado"><span class="badge '+(tarea.ok?"badge-ok":"badge-err")+'">'+(tarea.ok?TR("completado"):TR("error_2"))+"</span> " + TR("winsat_done")+fmtMmSs(tarea.duracion_s)+(tarea.error?" \u00b7 "+esc(tarea.error):"")+"</div>";
  }
  const abierto=!!SISTEMA.winsatDetalles;
  h+='<div class="winsat-detalles-cab"><button class="btn btn-mini winsat-toggle" id="winSatToggle">'+(abierto?TR("winsat_hide_details"):TR("winsat_show_details"))+"</button></div>";
  h+='<div class="winsat-detalles'+(abierto?"":" oculto")+'" id="winSatDetalles">'+
     WIN_SAT_COMPONENTES.map(c=>winSatFilaHtml(c[0],TR(c[1]))).join("")+"</div>";
  t.innerHTML=h;
  t.querySelector("#winSatActualizar").addEventListener("click",()=>{ SISTEMA.msgWinsat=null; cargarWinSAT(); });
  t.querySelector("#winSatEjecutar").addEventListener("click",ejecutarWinSAT);
  t.querySelector("#winSatToggle").addEventListener("click",()=>{ SISTEMA.winsatDetalles=!SISTEMA.winsatDetalles; reemplazarTarjetaWinSAT(); });
  return t;
}
// Reemplaza SOLO la tarjeta WinSAT (el polling no repinta el resto de la
// pestaña; solo actúa mientras la activa sea «Sistema»).
function reemplazarTarjetaWinSAT(){
  if(TAB==="sistema"){
    const viejo=$("tarjetaWinSAT"); if(viejo)viejo.replaceWith(renderWinSATCard());
  }
}
async function cargarWinSAT(){
  SISTEMA.cargandoWinsat=true; renderTabs();
  try{
    const r=await apiGet("/api/sistema/winsat");
    SISTEMA.winsat=r;
    SISTEMA.winsatTarea=r.tarea||SISTEMA.winsatTarea;
    if(SISTEMA.winsatTarea&&SISTEMA.winsatTarea.activo)iniciarPollWinSAT();
  }catch(err){
    SISTEMA.winsat={ok:false,error:String(err&&err.message?err.message:err)};
  }finally{ SISTEMA.cargandoWinsat=false; renderTabs(); }
}
// Consulta ligera del estado (no repone SISTEMA.winsat si la petición falla).
async function consultarWinSATEstado(){
  try{
    const r=await apiGet("/api/sistema/winsat");
    SISTEMA.winsat=r;
    SISTEMA.winsatTarea=r.tarea||SISTEMA.winsatTarea;
    if(SISTEMA.winsatTarea&&SISTEMA.winsatTarea.activo)iniciarPollWinSAT();
  }catch(err){ /* sin conexión: se conserva el último estado conocido */ }
  reemplazarTarjetaWinSAT();
}
function iniciarPollWinSAT(){
  detenerPollWinSAT(); // nunca deja dos temporizadores superpuestos
  SISTEMA.winsatPollTimer=setInterval(tickWinSAT,3000);
}
function detenerPollWinSAT(){
  if(SISTEMA.winsatPollTimer){ clearInterval(SISTEMA.winsatPollTimer); SISTEMA.winsatPollTimer=null; }
}
async function tickWinSAT(){
  try{
    const r=await apiGet("/api/sistema/winsat");
    SISTEMA.winsat=r;
    SISTEMA.winsatTarea=r.tarea||SISTEMA.winsatTarea;
    if(!SISTEMA.winsatTarea||!SISTEMA.winsatTarea.activo){
      detenerPollWinSAT(); // evaluación terminada: puntuaciones ya recargadas
    }
  }catch(err){
    detenerPollWinSAT(); // error de red: se detiene el sondeo
  }
  reemplazarTarjetaWinSAT();
}
async function ejecutarWinSAT(){
  if(SISTEMA.winsatPollTimer||(SISTEMA.winsatTarea&&SISTEMA.winsatTarea.activo))return;
  if(!window.confirm(
    TR("winsat_confirm_l1")+
    TR("winsat_confirm_l2")+
    TR("winsat_confirm_l3")+
    TR("winsat_confirm_l4")+
    TR("winsat_confirm_l5")+
    TR("continuar")))return;
  try{
    await api("/api/sistema/winsat/ejecutar",{});
    SISTEMA.msgWinsat=null;
    // Estado optimista: el botón queda deshabilitado y aparece el indicador
    // activo hasta que el primer tick del polling confirme.
    SISTEMA.winsatTarea={activo:true,transcurrida_s:0,ok:null,error:null};
    reemplazarTarjetaWinSAT();
    iniciarPollWinSAT();
  }catch(err){
    const msg=String(err&&err.message?err.message:err);
    if(err.status===403)SISTEMA.msgWinsat=mensajeError403(err);
    else if(err.status===409)SISTEMA.msgWinsat=TR("k")+msg; // ya hay evaluación en curso
    else SISTEMA.msgWinsat=TR("winsat_error_iniciar")+msg;
    reemplazarTarjetaWinSAT();
  }
}

// ---- Limpieza profunda: componentes obsoletos de Windows (WinSxS) -----------
// Reutiliza el mecanismo de mantenimiento asíncrono de la pestaña «Sistema»
// (hilo + _iniciar_operacion() en el backend + polling + salida en <pre>):
// acción «winsxs» de /api/sistema/mantenimiento/iniciar.
function renderWinsxsCard(){
  const t=document.createElement("section");
  t.className="tarjeta"; t.id="winsxsTarjeta";
  const est=SISTEMA.mant;
  const activo=!!(est&&est.activo&&est.accion==="winsxs");
  const otraActiva=!!(est&&est.activo&&est.accion!=="winsxs");
  const previo=est&&!activo&&est.accion==="winsxs"&&(est.codigo!=null||est.error);
  let h='<div class="sistema-cab"><div class="sistema-cab-izq"><h2>' + TR("winsxs_title") + '</h2></div>'+
    '<div class="sistema-cab-der"><button class="btn primario" id="btnWinsxs"'+(activo||otraActiva?" disabled":"")+">"+(activo?TR("limpiando"):TR("winsxs_btn"))+"</button></div></div>";
  h+='<div class="subtitulo" style="margin-bottom:8px">' + TR("winsxs_desc") + '</div>';
  h+='<div class="winsxs-nota">' + TR("winsxs_safe_note") + '</div>';
  if(SISTEMA.msgMant&&(!est||est.accion==="winsxs")){
    h+='<div class="sistema-estado'+(SISTEMA.msgMant.charAt(0)==="\u26a0"?" error":"")+'">'+esc(SISTEMA.msgMant)+"</div>";
  }
  if(activo){
    h+='<div class="mant-activo"><span class="mant-pulso"></span><span>' + TR("winsxs_running") + '</span><span class="mant-tiempo">'+fmtMmSs(est.transcurrida_s)+"</span></div>";
  }else if(previo){
    h+='<div class="mant-resultado"><span class="badge '+(est.ok?"badge-ok":"badge-err")+'">'+(est.ok?TR("completado"):TR("error_2"))+"</span> " + TR("winsxs_done")+(est.codigo==null?"\u2014":esc(String(est.codigo)))+TR("punto_duracion")+fmtMmSs(est.duracion_s)+"</div>";
  }
  if(est&&est.accion==="winsxs"&&est.salida){
    h+='<pre class="salida-sistema" id="winsxsSalida">'+esc(est.salida)+"</pre>"+
       '<div class="mant-salida-pie"><button class="btn btn-mini" id="winsxsCopiar">' + TR("copy_out_btn") + '</button></div>';
  }else if(est&&est.accion==="winsxs"&&!activo&&est.error){
    h+='<pre class="salida-sistema">'+esc(est.error)+"</pre>";
  }
  t.innerHTML=h;
  t.querySelector("#btnWinsxs").addEventListener("click",()=>iniciarWinsxs());
  const bc=t.querySelector("#winsxsCopiar");
  if(bc)bc.addEventListener("click",async()=>{
    const pre=t.querySelector("#winsxsSalida"); if(!pre)return;
    try{
      await api("/api/copy_clipboard",{texto:pre.textContent});
      bc.textContent=TR("copiado"); bc.classList.add("copiado");
      setTimeout(()=>{bc.textContent=TR("copiar_salida");bc.classList.remove("copiado");},1200);
    }catch(e){ /* sin portapapeles: el usuario puede copiar a mano del <pre> */ }
  });
  return t;
}
async function iniciarWinsxs(){
  if(SISTEMA.pollTimer||(SISTEMA.mant&&SISTEMA.mant.activo))return;
  // Confirmación previa obligatoria: la tarea puede tardar muchísimo.
  if(!window.confirm(
    TR("winsxs_confirm_l1")+
    TR("winsxs_confirm_l2")+
    TR("winsxs_confirm_l3")+
    TR("continuar")))return;
  try{
    await api("/api/sistema/mantenimiento/iniciar",{accion:"winsxs"});
    SISTEMA.msgMant=null;
    // Estado optimista: el botón queda deshabilitado y aparece el indicador
    // activo hasta que el primer tick del polling confirme.
    SISTEMA.mant={activo:true,accion:"winsxs",etiqueta:"WinSxS (DISM StartComponentCleanup)",
      transcurrida_s:0,salida:"",error:null,codigo:null,ok:null};
    reemplazarTarjetaMant();
    iniciarPollMant();
  }catch(err){
    const msg=String(err&&err.message?err.message:err);
    if(err.status===403)SISTEMA.msgMant=mensajeError403(err);
    else if(err.status===409)SISTEMA.msgMant=TR("k")+msg; // ya hay otra tarea en curso
    else SISTEMA.msgMant=TR("winsxs_error_iniciar")+msg;
    renderTabs();
  }
}

// ---- Pestaña «Actualizaciones» (winget) --------------------------------------
// Independiente del escaneo: se puede usar sin haber escaneado discos.
// Estado persistente: sobrevive a los re-renderizados parciales (buscador,
// toggle de versiones desconocidas, polling de la cola) sin repetir peticiones.
const ACTUALIZACIONES={lista:null,cargando:false,filtro:"",mostrarDesconocidas:false,sel:new Set(),estado:null,winget:null,msg:null,pollTimer:null};
function actColaActiva(){ return !!(ACTUALIZACIONES.estado&&ACTUALIZACIONES.estado.activo); }
// Datos visibles tras el filtro de búsqueda y el toggle de versiones
// desconocidas («Unknown»/«Desconocida»: winget no conoce su versión).
function actDatosVisibles(){
  const act=ACTUALIZACIONES;
  const f=(act.filtro||"").trim().toLowerCase();
  return (act.lista||[]).filter(p=>{
    if(!act.mostrarDesconocidas&&p.version_desconocida)return false;
    if(!f)return true;
    return String(p.nombre||"").toLowerCase().includes(f)||String(p.id||"").toLowerCase().includes(f);
  });
}
function actContador(){
  const act=ACTUALIZACIONES;
  if(act.winget===false)return TR("winget_no_disponible");
  if(act.cargando)return TR("consultando_winget");
  if(!act.lista)return TR("sin_buscar_todavia");
  const total=act.lista.length;
  const vis=actDatosVisibles().length;
  if(!total)return TR("todo_actualizado");
  // Contador sin redundancia con el título «Actualizaciones disponibles».
  let txt=(total===1?TR("act_1_disponible"):total+TRP("act_disponibles",total));
  if(vis!==total)txt+=TR("act_mostrando")+vis;
  return txt;
}
// Fila de la tabla: checkbox por fila + botón «Actualizar» individual. El
// botón (y su checkbox) se deshabilitan si hay cola activa o si el ID viene
// truncado con «…» (un ID truncado rompería el comando winget).
function actFilaHtml(p){
  const act=ACTUALIZACIONES;
  const truncado=!!p.id_truncado;
  const sel=act.sel.has(p.id);
  const cola=actColaActiva();
  const bloqueado=cola||truncado;
  const tituloTrunc=TR("el_id_viene_truncado_en_la_tabla_de_winget_no_se");
  const tituloChk=truncado?tituloTrunc:(cola?TR("ya_hay_una_cola_de_actualizacion_en_ejecucion"):TR("seleccionar_para_actualizar"));
  const tituloBtn=truncado?tituloTrunc:(cola?TR("ya_hay_una_cola_de_actualizacion_en_ejecucion"):TR("actualizar_quote")+p.nombre+TR("a_la_version")+p.version_disponible);
  return "<tr>"+
    '<td class="td-act-check"><input type="checkbox" class="chk-act" data-act-id="'+esc(p.id)+'"'+(sel?" checked":"")+(bloqueado?" disabled":"")+' title="'+esc(tituloChk)+'"></td>'+
    '<td class="td-programa">'+esc(p.nombre)+"</td>"+
    '<td class="td-act-id">'+esc(p.id)+(truncado?' <span class="badge badge-warn" title="'+esc(tituloTrunc)+'">' + TR("act_truncated") + '</span>':"")+"</td>"+
    "<td>"+esc(p.version_actual)+"</td>"+
    "<td>"+esc(p.version_disponible)+"</td>"+
    "<td>"+esc(p.origen)+"</td>"+
    '<td class="td-accion"><button class="btn btn-mini" data-act-actualizar="'+esc(p.id)+'"'+(bloqueado?" disabled":"")+' title="'+esc(tituloBtn)+'">'+(truncado?TR("act_truncated_id"):TR("act_update_btn"))+"</button></td>"+
    "</tr>";
}
// Repinta SOLO el <tbody>, el contador y los botones (el buscador conserva el
// foco mientras se escribe; mismo patrón que actualizarTbodyInicio).
function actActualizarTbody(){
  const act=ACTUALIZACIONES;
  const tbody=$("actTbody"); if(!tbody)return;
  const vis=actDatosVisibles();
  if(act.cargando){
    tbody.innerHTML='<tr><td colspan="7" class="td-vacio">' + TR("act_winget_loading") + '</td></tr>';
  }else if(act.winget===false){
    tbody.innerHTML='<tr><td colspan="7" class="td-vacio">' + TR("winget_missing") + '</td></tr>';
  }else if(!vis.length){
    let vacio;
    if(!act.lista)vacio=TR("act_no_list");
    else if(!act.lista.length)vacio=TR("act_all_up_to_date");
    else vacio=TR("act_no_match");
    tbody.innerHTML='<tr><td colspan="7" class="td-vacio">'+esc(vacio)+"</td></tr>";
  }else{
    tbody.innerHTML=vis.map(actFilaHtml).join("");
  }
  const cont=$("actContador"); if(cont)cont.textContent=actContador();
  actActualizarBotones();
}
// Sincroniza el botón «Actualizar seleccionados (N)» y el checkbox general.
function actActualizarBotones(){
  const act=ACTUALIZACIONES;
  const btn=$("btnActSel");
  if(btn){
    const n=act.sel.size;
    btn.disabled=!n||actColaActiva();
    btn.textContent=n?(TR("actualizar_seleccionados")+n+")"):TR("actualizar_seleccionados_2");
  }
  const chkTodo=$("actChkTodo");
  if(chkTodo){
    const selRows=actDatosVisibles().filter(p=>!p.id_truncado);
    chkTodo.checked=selRows.length>0&&selRows.every(p=>act.sel.has(p.id));
    chkTodo.disabled=actColaActiva()||!selRows.length;
  }
}
function renderActLista(){
  const act=ACTUALIZACIONES;
  const t=document.createElement("section");
  t.className="tarjeta"; t.id="actListaTarjeta";
  let h='<div class="sistema-cab"><div class="sistema-cab-izq"><h2>' + TR("act_title") + '</h2>'+
    '<span class="sistema-contador" id="actContador">'+esc(actContador())+"</span></div>"+
    '<div class="sistema-cab-der">'+
    '<label class="sel-todo act-toggle" title="' + esc(TR("act_desconocidas_tip")) + '"><input type="checkbox" id="actChkDesconocidas"'+(act.mostrarDesconocidas?" checked":"")+"> " + TR("act_mostrar_desconocidas") + "</label>"+
    '<input type="text" id="actBuscador" placeholder="' + esc(TR("act_buscar_ph")) + '" value="'+esc(act.filtro)+'">'+
    '<button class="btn btn-mini" id="btnBuscarAct"'+(act.cargando?" disabled":"")+">"+(act.cargando?TR("buscando"):TR("buscar_actualizaciones"))+"</button>"+
    '<button class="btn primario" id="btnActSel">'+TR("act_actualizar_sel")+"</button>"+
    "</div></div>";
  if(act.winget===false){
    h+='<div class="sistema-aviso">⚠ '+esc(act.msg||TR("winget_missing"))+"</div>";
  }else if(act.msg){
    h+='<div class="sistema-estado'+(act.msg.charAt(0)==="⚠"?" error":"")+'">'+esc(act.msg)+"</div>";
  }
  h+='<table class="tabla-act"><thead><tr>'+
     '<th class="th-act-check"><input type="checkbox" id="actChkTodo" title="' + esc(TR("act_chk_todo_tip")) + '"></th>'+
     "<th>" + TR("programa_th") + "</th><th>ID</th><th>" + TR("actual_th") + "</th><th>" + TR("disponible_th") + "</th><th>" + TR("origen_th") + "</th>"+
     '<th class="th-accion">' + TR("accion_th") + '</th></tr></thead><tbody id="actTbody"></tbody></table>';
  t.innerHTML=h;
  $("contenido").appendChild(t);
  actActualizarTbody();
  // El buscador solo repinta el <tbody>: el foco se conserva al escribir.
  $("actBuscador").addEventListener("input",()=>{ ACTUALIZACIONES.filtro=$("actBuscador").value; actActualizarTbody(); });
  $("actChkDesconocidas").addEventListener("change",()=>{ ACTUALIZACIONES.mostrarDesconocidas=$("actChkDesconocidas").checked; actActualizarTbody(); });
  $("btnBuscarAct").addEventListener("click",()=>cargarActualizaciones());
  $("btnActSel").addEventListener("click",()=>actActualizarSeleccionados());
  $("actChkTodo").addEventListener("change",()=>{
    const chk=$("actChkTodo");
    for(const p of actDatosVisibles()){
      if(p.id_truncado)continue;
      if(chk.checked)ACTUALIZACIONES.sel.add(p.id); else ACTUALIZACIONES.sel.delete(p.id);
    }
    actActualizarTbody();
  });
  // Delegación de eventos: checkboxes y botones por fila enlazados por data-id.
  const tbody=$("actTbody");
  tbody.addEventListener("change",ev=>{
    const chk=ev.target.closest("input.chk-act");
    if(!chk)return;
    if(chk.checked)ACTUALIZACIONES.sel.add(chk.dataset.actId); else ACTUALIZACIONES.sel.delete(chk.dataset.actId);
    actActualizarBotones();
  });
  tbody.addEventListener("click",ev=>{
    const btn=ev.target.closest("button[data-act-actualizar]");
    if(!btn||btn.disabled)return;
    actLanzarCola([btn.dataset.actActualizar]);
  });
  return t;
}
// Nombre legible del paquete en curso (id -> nombre desde la lista cargada).
function actNombrePaquete(id){
  if(!id)return "";
  const p=(ACTUALIZACIONES.lista||[]).find(x=>x.id===id);
  return p?(p.nombre+" ("+p.id+")"):String(id);
}
// Bloque de progreso: barra completados/total, indicador activo con nombre y
// cronómetro mm:ss, botón «Detener cola» y salida acumulada con «Copiar
// salida». Durante y después de la ejecución.
function renderActProgreso(){
  const t=document.createElement("section");
  t.className="tarjeta"; t.id="actProgresoTarjeta";
  const est=ACTUALIZACIONES.estado;
  const activo=!!(est&&est.activo);
  const cancelando=!!(est&&est.cancelando);
  // v1.6.0: la cola es compartida; en modo «install» la redacción pasa de
  // «actualizaciones/paquetes» a «instalación/apps».
  const esInstal=!!(est&&est.modo==="install");
  const unidad=esInstal?"apps":TR("unidad_paquetes");
  let h='<div class="sistema-cab"><div class="sistema-cab-izq"><h2>'+(esInstal?TR("progreso_de_instalacion"):TR("progreso_actualizaciones"))+"</h2></div></div>";
  // v2.1 (M4): estado previo persistido SIN ninguna ejecución (sin cola, sin
  // resultados y sin total) se muestra como «sin ejecuciones», no como
  // «0 / 0 paquetes procesados».
  const sinEjecuciones=!!(est&&!est.activo&&!(est.resultados&&est.resultados.length)&&!(Number(est.total)||0));
  if(!est||sinEjecuciones){
    h+='<div class="subtitulo" style="margin:6px 4px 2px">' + TR("act_no_runs_note") + '</div>';
  }else{
    const total=Number(est.total)||0;
    const comp=Number(est.completados)||0;
    const pct=total?Math.min(100,Math.round(comp/total*100)):0;
    h+='<div class="act-barra" title="'+esc(comp+TR("of_sep")+total+" "+unidad+TR("procesados_suffix"))+'"><div class="act-barra-relleno'+(cancelando?" cancelling":"")+'" style="width:'+pct+'%"></div></div>';
    h+='<div class="act-progreso-txt">'+esc(comp+" / "+total+" "+unidad)+(activo?"":TR("procesados_suffix"))+"</div>";
    if(activo){
      h+='<div class="mant-activo"><span class="mant-pulso"></span><span>' + TR("running_prefix")+esc(actNombrePaquete(est.actual)||"…")+"</span>"+
         (cancelando?'<span class="badge badge-warn">' + TR("act_stopping_pkg") + '</span>':'<span class="mant-tiempo">'+esc(fmtMmSs(est.transcurrida_s))+"</span>")+
         "</div>"+
         '<div class="act-detener-pie"><button class="btn btn-mini" id="btnDetenerAct"'+(cancelando?" disabled":"")+">"+(cancelando?TR("deteniendo_ellipsis"):TR("detener_cola"))+"</button></div>";
    }else if(est.resultados&&est.resultados.length){
      const nOk=est.resultados.filter(r=>r.ok).length;
      const nErr=est.resultados.length-nOk;
      h+='<div class="mant-resultado"><span class="badge '+(nErr?"badge-warn":"badge-ok")+'">'+(cancelando?TR("cancelada"):TR("completada"))+"</span> "+esc(nOk+TR("of_sep")+est.resultados.length+" "+unidad+(esInstal?TR("instalados_suffix"):TR("actualizados_suffix"))+(nErr?" · "+nErr+TR("con_error"):"")+(cancelando?TR("cola_detenida_tras_el_paquete_en_curso"):""))+TR("punto_duracion")+esc(fmtMmSs(est.duracion_s))+"</div>";
      for(const r of est.resultados){
        h+='<div class="act-result"><span class="badge '+(r.ok?"badge-ok":"badge-err")+'">'+(r.ok?"OK":TR("fallo"))+'</span> <span class="act-result-id">'+esc(r.id)+'</span> <span class="act-result-msg'+(r.ok?"":" fallo")+'">'+esc(r.error_tipo==="version_no_determinada"?TR("version_no_determinada"):(r.mensaje||""))+"</span></div>";
        if(!r.ok&&r.comando){
          // Paquete en ámbito de usuario que no pudo actualizarse desde el
          // modo administrador: aviso claro + comando exacto con botón
          // rápido «Copiar comando» (lo copia al portapapeles).
          h+='<div class="act-ambito-fallo">'+
             '<div class="act-ambito-aviso">⚠ '+esc(r.mensaje||TR("el_paquete_esta_instalado_en_el_ambito_de_usuari"))+"</div>"+
             '<div class="act-comando-fila"><code class="act-comando">'+esc(r.comando)+"</code>"+
             '<button class="btn btn-mini" data-act-copiar-comando="'+esc(r.comando)+'" title="' + esc(TR("copiar_cmd_tip")) + '">' + TR("copy_cmd_btn") + '</button></div></div>';
        }
      }
    }
    if(est.error){
      h+='<div class="sistema-estado error">'+esc(TR("error_en_la_cola")+est.error)+"</div>";
    }
  }
  if(est&&est.salida){
    h+='<pre class="salida-sistema" id="actSalida">'+esc(est.salida)+"</pre>"+
       '<div class="mant-salida-pie"><button class="btn btn-mini" id="actCopiar">' + TR("copy_out_btn") + '</button></div>';
  }
  t.innerHTML=h;
  const bd=t.querySelector("#btnDetenerAct");
  if(bd)bd.addEventListener("click",()=>detenerColaAct());
  const bc=t.querySelector("#actCopiar");
  if(bc)bc.addEventListener("click",async()=>{
    const pre=t.querySelector("#actSalida"); if(!pre)return;
    try{
      await api("/api/copy_clipboard",{texto:pre.textContent});
      bc.textContent=TR("copiado"); bc.classList.add("copiado");
      setTimeout(()=>{bc.textContent=TR("copiar_salida");bc.classList.remove("copiado");},1200);
    }catch(e){ /* sin portapapeles: el usuario puede copiar a mano del <pre> */ }
  });
  // Botones rápidos «Copiar comando» del detalle de fallos por ámbito de
  // usuario (cada uno lleva su comando exacto en data-act-copiar-comando).
  t.querySelectorAll("button[data-act-copiar-comando]").forEach(b=>{
    b.addEventListener("click",async()=>{
      const cmd=b.getAttribute("data-act-copiar-comando")||"";
      try{
        await api("/api/copy_clipboard",{texto:cmd});
        b.textContent=TR("copiado"); b.classList.add("copiado");
        setTimeout(()=>{b.textContent=TR("copiar_comando");b.classList.remove("copiado");},1200);
      }catch(e){ /* sin portapapeles: el usuario puede copiar a mano del <code> */ }
    });
  });
  return t;
}
// Reemplaza SOLO la tarjeta de progreso (el polling no repinta la lista).
function reemplazarTarjetaActProgreso(){
  if(TAB!=="actualizaciones")return;
  const viejo=$("actProgresoTarjeta");
  if(viejo)viejo.replaceWith(renderActProgreso());
}
function renderActualizaciones(){
  const cont=$("contenido");
  // renderActLista() se añade a sí misma a #contenido internamente (necesario
  // para enlazar sus controles por getElementById) y devuelve la tarjeta:
  // aquí NO se vuelve a hacer appendChild (duplicaría la tarjeta).
  renderActLista();
  // El bloque de progreso compartido (cola de actualizaciones e instalación de
  // apps) queda justo debajo de la lista de winget, que es su origen principal.
  cont.appendChild(renderActProgreso());
  // v1.6.0: tarjeta «Instalar apps recomendadas» (catálogo CERRADO de winget)
  // debajo de la lista de actualizaciones.
  cont.appendChild(renderRecomendadas());
  // v1.4.0: auditor de drivers y firmware (enlaces oficiales), al final del
  // bloque de winget. Se dibuja siempre (estado inicial + botón «Analizar
  // hardware»); la consulta es bajo demanda, nunca automática.
  cont.appendChild(renderDriversAuditor());
  // Carga diferida: solo en el primer render (sin lista, sin consulta en curso
  // y sin mensaje previo). Si un intento ya falló (msg≠null) NO se re-lanza
  // automáticamente: evita un bucle de peticiones tras un error y deja el
  // refresco en el botón «Buscar actualizaciones».
  if(!ACTUALIZACIONES.lista&&!ACTUALIZACIONES.cargando&&!ACTUALIZACIONES.msg)cargarActualizaciones();
  // v1.6.0: carga diferida del catálogo cerrado de apps recomendadas (una
  // sola vez; un intento fallido no se reintenta en bucle: msg≠null lo frena).
  if(!RECOMENDADAS.cats&&!RECOMENDADAS.cargando&&!RECOMENDADAS.msg)cargarRecomendadas();
  // Si el estado conocido dice que hay cola activa pero el polling no corre
  // (p. ej. se detuvo por un fallo de red), se retoma automáticamente.
  if(actColaActiva()&&!ACTUALIZACIONES.pollTimer)iniciarPollAct();
}
// Al abrir la pestaña «Actualizaciones»: consulta del estado real de la cola
// (retoma el polling si quedó una activa, p. ej. tras recargar la página).
function alAbrirActualizaciones(){ consultarEstadoAct(); }
async function consultarEstadoAct(){
  try{
    const r=await apiGet("/api/actualizaciones/estado");
    ACTUALIZACIONES.estado=r.estado;
    if(r.winget===false)ACTUALIZACIONES.winget=false;
    // v1.6.0: si la cola activa es de instalación de apps, la instantánea
    // alimenta el estado en vivo de la tarjeta «Instalar apps recomendadas».
    if(r.estado&&r.estado.modo==="install")RECOMENDADAS.ultimoInstal=r.estado;
    if(ACTUALIZACIONES.estado&&ACTUALIZACIONES.estado.activo)iniciarPollAct();
  }catch(err){ /* sin conexión: se conserva el último estado conocido */ }
  reemplazarTarjetaActProgreso();
}
// Consulta `winget upgrade` y refresca la lista (limpia la selección).
// Blindada contra congelaciones: guarda de petición duplicada, timeout de
// red con AbortController (130 s > peor caso del backend: 2 × 60 s con el
// fallback de fuente) y `finally` que SIEMPRE restaura `cargando=false`
// repinta, aunque el renderizado lance alguna excepción.
const ACT_TIMEOUT_LISTAR_MS=130000;
async function cargarActualizaciones(){
  if(ACTUALIZACIONES.cargando)return; // ya hay una consulta en curso
  ACTUALIZACIONES.cargando=true; ACTUALIZACIONES.msg=null;
  try{
    if(TAB==="actualizaciones")renderTabs();
    try{
      const r=await apiGet("/api/actualizaciones/listar",ACT_TIMEOUT_LISTAR_MS);
      ACTUALIZACIONES.winget=r.winget!==false;
      if(r.ok){
        ACTUALIZACIONES.lista=r.paquetes||[];
        ACTUALIZACIONES.sel.clear();
        // Fallback de fuente activado en el backend (msstore no respondió a
        // tiempo): informar claramente qué respondió y cuánto tardó.
        if(r.fuente==="winget"){
          ACTUALIZACIONES.msg=TR("microsoft_store_no_respondio_a_tiempo_listado")+
            TR("obtenido_solo_de_la_fuente_winget")+
            (r.duracion_s!=null?" en "+r.duracion_s+" s":"")+".";
        }
      }else if(r.winget===false){
        // winget ausente: estado estructurado con instrucciones de instalación.
        ACTUALIZACIONES.lista=null;
        ACTUALIZACIONES.msg=TR("k")+(r.mensaje||TR("winget_no_disponible_en_este_equipo"));
      }else{
        // winget existe pero el comando falló (timeout/fuente): se conserva la
        // lista anterior y el error se muestra en la tarjeta.
        ACTUALIZACIONES.msg=TR("k")+(r.mensaje||TR("winget_fallo"));
      }
    }catch(err){
      if(err&&err.name==="AbortError"){
        ACTUALIZACIONES.msg=TR("timeout_al_consultar_winget_la_respuesta_tardo")+
          TR("mas_de")+Math.round(ACT_TIMEOUT_LISTAR_MS/1000)+TR("s_intentalo_de_nuevo");
      }else{
        ACTUALIZACIONES.msg=TR("error_al_consultar_winget")+(err&&err.message?err.message:err);
      }
    }
  }finally{
    ACTUALIZACIONES.cargando=false;
    try{ if(TAB==="actualizaciones")renderTabs(); }
    catch(e){ /* el repintado nunca debe dejar la pestaña congelada */ }
  }
}
// Lanza la cola de actualización (individual o por lotes) y arranca el polling.
async function actLanzarCola(ids){
  if(actColaActiva()||!ids||!ids.length)return;
  try{
    await api("/api/actualizaciones/actualizar",{ids});
    ACTUALIZACIONES.msg=null;
    // Estado optimista: los botones quedan deshabilitados y aparece el
    // indicador activo hasta que el primer tick del polling confirme.
    ACTUALIZACIONES.estado={activo:true,cancelando:false,actual:ids[0],
      completados:0,total:ids.length,resultados:[],salida:"",
      transcurrida_s:0,duracion_s:null,error:null};
    ACTUALIZACIONES.sel.clear();
    if(TAB==="actualizaciones")renderTabs();
    iniciarPollAct();
  }catch(err){
    const msg=String(err&&err.message?err.message:err);
    ACTUALIZACIONES.msg=err.status===409?(TR("k")+msg):(TR("error_al_iniciar_la_actualizacion")+msg);
    if(TAB==="actualizaciones")renderTabs();
  }
}
function actActualizarSeleccionados(){ actLanzarCola([...ACTUALIZACIONES.sel]); }
// Cancelación cooperativa: la cola se detiene ENTRE paquetes (el instalador
// en curso termina antes). El backend responde y el polling lo confirma.
async function detenerColaAct(){
  try{
    await api("/api/actualizaciones/cancelar",{});
    if(ACTUALIZACIONES.estado)ACTUALIZACIONES.estado={...ACTUALIZACIONES.estado,cancelando:true};
  }catch(err){
    ACTUALIZACIONES.msg=TR("error_al_detener_la_cola")+(err&&err.message?err.message:err);
  }
  reemplazarTarjetaActProgreso();
}
function iniciarPollAct(){
  if(ACTUALIZACIONES.pollTimer)return;
  ACTUALIZACIONES.pollTimer=setInterval(tickActualizaciones,1500);
}
function detenerPollAct(){
  if(ACTUALIZACIONES.pollTimer){clearInterval(ACTUALIZACIONES.pollTimer);ACTUALIZACIONES.pollTimer=null;}
}
async function tickActualizaciones(){
  let r;
  try{
    r=await apiGet("/api/actualizaciones/estado");
  }catch(err){
    detenerPollAct(); // error de red: se detiene el sondeo, se conserva el estado
    return;
  }
  const antes=ACTUALIZACIONES.estado;
  ACTUALIZACIONES.estado=r.estado;
  if(r.winget===false)ACTUALIZACIONES.winget=false;
  // v1.6.0: cola de instalación de apps recomendadas (modo «install»): se
  // conserva la última instantánea para el estado en vivo de esa tarjeta.
  if(r.estado&&r.estado.modo==="install")RECOMENDADAS.ultimoInstal=r.estado;
  const esInstal=!!(r.estado&&r.estado.modo==="install");
  const termino=!!(antes&&antes.activo&&r.estado&&!r.estado.activo);
  if(!r.estado.activo)detenerPollAct(); // cola terminada
  if(TAB==="actualizaciones"){
    if(termino&&!esInstal){
      // Cola de actualización terminada: refresca automáticamente el listado
      // (los paquetes actualizados desaparecen de winget upgrade). En la cola
      // de instalación el listado no cambia: solo se repinta el estado.
      await cargarActualizaciones();
      return;
    }
    reemplazarTarjetaActProgreso();
    recActualizarEstado();
    // Instalación terminada: redetecta las apps instaladas para que las
    // recién instaladas aparezcan con checkbox desactivado y «Instalada».
    if(termino&&esInstal)cargarRecomendadas();
  }
}

// ---- v1.6.0: «Instalar apps recomendadas» (catálogo CERRADO de winget) -------
// Instalación con un clic de un conjunto cerrado de IDs oficiales
// (APPS_RECOMENDADAS del backend). El servidor valida de nuevo cada id en
// POST /api/actualizaciones/instalar y rechaza con 400 cualquier otro: aquí
// solo se ofrece lo que devuelve GET /api/actualizaciones/recomendadas.
// La instalación REUTILIZA la cola/estado en segundo plano de las
// actualizaciones (modo «install»): el polling compartido
// (tickActualizaciones) alimenta el estado en vivo de esta tarjeta y el
// botón «Detener cola» de la tarjeta de progreso la detiene entre apps.
const RECOMENDADAS={cats:null,cargando:false,sel:new Set(),msg:null,ultimoInstal:null,winget:null,instaladas:null,amdnrRuta:null};
// v2.0.x: AMDNR Launcher ya es una tarjeta NORMAL del catálogo (se instala con
// «Instalar seleccionadas»); no existe estado especial ni sondeo propio.
// Nombre legible de un id del catálogo (mensajes y filas de resultado).
function recNombreApp(id){
  for(const cat of (RECOMENDADAS.cats||[])){
    for(const a of (cat.apps||[]))if(a.id===id)return RECAPP_NOM_TXT(a.nombre);
  }
  return String(id||"");
}
function recContador(){
  const rec=RECOMENDADAS;
  if(rec.winget===false)return TR("winget_no_disponible");
  if(rec.cargando)return TR("consultando_catalogo");
  if(!rec.cats)return TR("catalogo_no_cargado");
  const total=rec.cats.reduce((n,c)=>n+(c.apps||[]).length,0);
  let txt=total+" apps";
  // Detección de instaladas (winget list): solo si el backend la devolvió.
  if(rec.instaladas)txt+=" \u00b7 "+rec.instaladas.size+TRP("instalada_s",rec.instaladas.size);
  if(rec.sel.size)txt+=" \u00b7 "+rec.sel.size+TRP("seleccionada_s",rec.sel.size);
  return txt;
}
// ---- v1.7.x: mosaicos visuales estilo Menú Inicio de Windows 11 -------------
// Emblemas 100% OFFLINE (inline y en /static/icons/, sin ninguna URL externa):
// cada app del catálogo tiene su logo oficial empaquetado localmente (incluido
// dentro del .exe); si faltara el archivo, el respaldo automático es la baldosa
// redondeada del color característico con sus iniciales. La selección se pinta con
// borde azul #0a84ff y badge «✓» (refleja el contador de «Instalar
// seleccionadas (N)»).
const MOSAICO_COLORES={
  "Brave.Brave":"#fb542b",
  "Mozilla.Firefox":"#e66000",
  "Google.Chrome":"#4285f4",
  "Valve.Steam":"#1a9fff",
  "Discord.Discord":"#5865f2",
  "EpicGames.EpicGamesLauncher":["#e8e8e8","#161616"],
  "OBSProject.OBSStudio":"#565660",
  "Overwolf.CurseForge":"#f1621c",
  "7zip.7zip":"#2e7cd6",
  "VideoLAN.VLC":"#f07800",
  "Notepad++.Notepad++":"#3fa45b",
  "voidtools.Everything":"#2f8fe8",
  "Microsoft.PowerToys":"#7b52ab",
  "Microsoft.VisualStudioCode":"#0078d4",
  "RARLab.WinRAR":"#c8102e",
  "EclipseAdoptium.Temurin.21.JRE":"#e76f00",
  "OpenAI.ChatGPT":"#10a37f",
  "Anthropic.Claude":"#d97757",
  "Google.GeminiDesktop":"#8e75ff",
  "Google.Antigravity":"#4f8cff",
  "Ollama.Ollama":["#f2f2f2","#161616"],
  "ElementLabs.LMStudio":"#6e56cf",
  "Microsoft.PowerShell":"#2e6db4",
  "Git.Git":"#f05133",
  "OpenJS.NodeJS.LTS":"#3c873a",
  "Python.PythonInstallManager":"#3776ab",
  "Rustlang.Rustup":"#ce422b",
  "Microsoft.VisualStudio.2022.BuildTools":"#844fba",
  "JRSoftware.InnoSetup":"#1f6fb2",
  "Roblox.RobloxStudio":"#e2231a",
  "DEVCOM.Lua":"#02569c",
  "Niko1221.Strata":"#d08c3a",
  "Anomaly.OpenCode":"#cf5a2c",
  // Bloatware opcional (tarjeta de Ajustes):
  "Microsoft.Copilot":"#3b78f1",
  "Microsoft.BingNews":"#008373",
  "Microsoft.BingWeather":"#f2a900",
  "Microsoft.Getstarted":"#3fa0dd",
  "Microsoft.MicrosoftSolitaireCollection":"#107c10",
  "Clipchamp.Clipchamp":"#4b53c0",
  "Microsoft.People":"#0d7bd7",
  "Microsoft.Todos":"#1e8f4e",
  // v2.0.x: AMDNR Launcher (id real del catálogo «AMDNR»; el viejo typo
  // «AMDRN» rompía el mosaico y caía en el monograma naranja de respaldo):
  "AMDNR":"#f97316",
};
// Iniciales del emblema genérico (máx. 2 caracteres): siglas conocidas o
// primeras letras de las palabras del nombre.
const MOSAICO_INICIALES={
  "7zip.7zip":"7Z","VideoLAN.VLC":"VLC","Notepad++.Notepad++":"N+",
  "voidtools.Everything":"Ev","Microsoft.PowerToys":"PT",
  "Microsoft.VisualStudioCode":"VS","RARLab.WinRAR":"WR",
  "EclipseAdoptium.Temurin.21.JRE":"J","OpenAI.ChatGPT":"AI",
  "Anthropic.Claude":"AI","ElementLabs.LMStudio":"LM",
  "Microsoft.PowerShell":"PS","OpenJS.NodeJS.LTS":"JS",
  "Python.PythonInstallManager":"Py","Rustlang.Rustup":"Rs",
  "Microsoft.VisualStudio.2022.BuildTools":"VS","JRSoftware.InnoSetup":"IS",
  "Roblox.RobloxStudio":"R","DEVCOM.Lua":"L",
  "Microsoft.Copilot":"C","Microsoft.BingNews":"BN","Microsoft.BingWeather":"BW",
  "Microsoft.Getstarted":"GS","Microsoft.MicrosoftSolitaireCollection":"SC",
  "Clipchamp.Clipchamp":"C","Microsoft.People":"P","Microsoft.Todos":"TD",
};
function mosaicoIniciales(id,nombre){
  if(MOSAICO_INICIALES[id])return MOSAICO_INICIALES[id];
  const p=String(nombre||id||"?").replace(/[^\p{L}\p{N} ]/gu," ").trim().split(/\s+/);
  return ((p[0]||"?")[0]+(p[1]?p[1][0]:"")).toUpperCase();
}
// Emblema SVG inline (sin URLs externas): fondo redondeado del color
// característico + iniciales. `fg` opcional para emblemas de fondo claro.
function mosaicoSvg(id,nombre,fg){
  const c=MOSAICO_COLORES[id]||"#5e5ce6";
  const color=Array.isArray(c)?c[0]:c;
  const texto=Array.isArray(c)?c[1]:(fg||"#ffffff");
  const ini=mosaicoIniciales(id,nombre);
  const tam=ini.length>1?15:17;
  return '<svg class="mos-ico" viewBox="0 0 40 40" width="34" height="34" role="img" aria-hidden="true">'+
    '<rect x="1" y="1" width="38" height="38" rx="9" fill="'+esc(color)+'" stroke="rgba(255,255,255,.14)"/>'+
    '<text x="20" y="21" text-anchor="middle" dominant-baseline="central" '+
    'font-family="Segoe UI,Arial,sans-serif" font-size="'+tam+'" font-weight="700" fill="'+esc(texto)+'">'+
    esc(ini)+"</text></svg>";
}
// Logo oficial local: /static/icons/<winget-id>.svg|.png (empaquetado en el
// .exe vía Tauri; se sirve desde assets/static/icons/ por el micro-servidor).
function recLogoHtml(a){
  return '<img class="rec-tile-img" src="/static/icons/'+esc(a.id)+'.svg" alt="'+esc(RECAPP_NOM_TXT(a.nombre))+'" width="36" height="36">';
}
// Cadena de respaldo automática: .svg fallido → se reintenta con .png → con
// .ico (el logo oficial de NVIDIA Profile Inspector solo existe como .ico);
// si también falla, se quita el <img> y queda visible el monograma inline que
// está apilado debajo (misma celda de la grilla .rec-tile-ico).
function recLogoFallback(img){
  const src=String(img.getAttribute&&img.getAttribute("src")||img.src||"");
  if(/\.svg$/.test(src))img.src=src.replace(/\.svg$/,".png");
  else if(/\.png$/.test(src))img.src=src.replace(/\.png$/,".ico");
  else img.remove();
}
// Cuando el logo oficial carga bien, se oculta el monograma apilado debajo
// para que el mosaico muestre SOLO la imagen; el monograma queda como respaldo
// únicamente cuando la imagen falla (recLogoFallback lo quita del DOM).
function recLogoListo(img){
  const caja=img.closest?img.closest(".rec-tile-ico"):img.parentElement;
  const mono=caja&&caja.querySelector?caja.querySelector(".mos-ico"):null;
  if(mono)mono.style.display="none";
}
// Sustituye los manejadores inline (onload/onerror) por listeners en fase de
// captura sobre document: CSP con script-src 'self' bloquea el código inline,
// pero los listeners delegados siguen disparando recLogoListo/recLogoFallback
// al cargar o fallar cualquier <img class="rec-tile-img"> (cadena .svg→.png→.ico).
if(typeof document!=="undefined"&&document.addEventListener){
  document.addEventListener("load",function(e){
    const t=e.target;
    if(t&&t.classList&&t.classList.contains("rec-tile-img"))recLogoListo(t);
  },true);
  document.addEventListener("error",function(e){
    const t=e.target;
    if(t&&t.classList&&t.classList.contains("rec-tile-img"))recLogoFallback(t);
  },true);
}
// Orden de secciones pedido para la cuadrícula de mosaicos (las categorías
// desconocidas del backend se añaden al final conservando su orden relativo).
const REC_ORDEN_CATS=["Navegadores","Juegos y streaming","IA y Asistentes",
                      "Utilidades esenciales","Terminal y línea de comandos",
                      "Desarrollo e IA"];
// v2.0.x: orden natural de nombres — ESPEJO EXACTO del comparador Rust
// `orden_natural_nombres` (backend): nombres que empiezan por letra van
// A–Z (sin distinguir mayúsculas ni acentos); los que empiezan por dígito
// van SIEMPRE al final, ascendentes por su prefijo numérico (así «7-Zip»
// queda DESPUÉS de «WinRAR» en «Utilidades esenciales»).
function normalizarNombreJS(s){
  return String(s==null?"":s).toLowerCase()
    .replace(/[áàâäã]/g,"a").replace(/[éèêë]/g,"e")
    .replace(/[íìîï]/g,"i").replace(/[óòôöõ]/g,"o")
    .replace(/[úùûü]/g,"u").replace(/ñ/g,"n").replace(/ç/g,"c");
}
function ordenNaturalNombres(a,b){
  const na=normalizarNombreJS(a),nb=normalizarNombreJS(b);
  const digA=/^[0-9]/.test(na),digB=/^[0-9]/.test(nb);
  if(!digA&&!digB)return na<nb?-1:(na>nb?1:0);
  if(digA&&!digB)return 1;
  if(!digA&&digB)return -1;
  const pa=parseInt(na,10),pb=parseInt(nb,10); // prefijo numérico como número
  return (pa-pb)||na.localeCompare(nb);
}
function recCatsOrdenadas(){
  const cats=RECOMENDADAS.cats||[];
  const idx=c=>{const i=REC_ORDEN_CATS.indexOf(c&&c.categoria);return i<0?99:i;};
  // v2.0.x: las apps de cada sección se ordenan con el comparador natural
  // compartido con el backend (letras A–Z; dígitos al final: «7-Zip» último).
  return cats.map((c,i)=>({c,i})).sort((a,b)=>idx(a.c)-idx(b.c)||a.i-b.i)
    .map(x=>({...x.c,apps:[...(x.c.apps||[])]
      .sort((a,b)=>ordenNaturalNombres(a&&a.nombre,b&&b.nombre))}));
}
// Mosaico de app: botón con emblema SVG en color, nombre centrado y badge de
// selección «✓» (azul #0a84ff) o «Instalada» si ya está en el equipo
// (deshabilitado). También se deshabilita si hay una cola activa.
// v2.0.x: TODAS las apps del catálogo (incluido AMDNR Launcher) comparten
// esta tesela normal: clic para seleccionar → «Instalar seleccionadas».
function recAppHtml(a,bloqueado){
  const rec=RECOMENDADAS;
  const instalada=!!(rec.instaladas&&rec.instaladas.has(a.id));
  const sel=rec.sel.has(a.id)&&!instalada;
  const deshab=bloqueado||instalada;
  // La nota informativa de la app (p. ej. Helium) vive SOLO aquí, en el
  // atributo title de la tarjeta: ya no hay subtítulos sueltos bajo la
  // categoría ni mosaicos especiales con botones propios.
  const nota=a.nota?(" — "+a.nota):"";
  const titulo=instalada
    ?t("rec_ya_instalada_titulo")+nota
    :(bloqueado?TR("ya_hay_una_cola_en_ejecucion")
               :TR("instalar_quote")+RECAPP_NOM_TXT(a.nombre)+TR("ultima_version_oficial")+nota);
  return '<button type="button" class="rec-tile'+(sel?" seleccionada":"")+(instalada?" instalada":"")+'"'+
    ' data-rec-id="'+esc(a.id)+'" title="'+esc(titulo)+'"'+(deshab?" disabled":"")+">"+
    '<span class="rec-tile-ico">'+mosaicoSvg(a.id,a.nombre)+recLogoHtml(a)+"</span>"+
    '<span class="rec-tile-nom">'+esc(RECAPP_NOM_TXT(a.nombre))+"</span>"+
    (instalada
      ?'<span class="badge badge-ok rec-tile-inst">'+esc(t("instalada"))+'</span>'
      :'<span class="rec-tile-marca" aria-hidden="true">✓</span>')+
    "</button>";
}
// Estado en vivo de la tarjeta: barra + indicador activo mientras se instala
// (o fila de resultado al terminar), reutilizando las clases de la tarjeta de
// progreso compartida. «ultimoInstal» solo se rellena en modo «install».
function recEstadoHtml(){
  const est=RECOMENDADAS.ultimoInstal;
  if(!est)return "";
  const activo=!!est.activo;
  const cancelando=!!est.cancelando;
  let h="";
  const total=Number(est.total)||0;
  const comp=Number(est.completados)||0;
  if(activo||total){
    const pct=total?Math.min(100,Math.round(comp/total*100)):0;
    h+='<div class="act-barra" title="'+esc(comp+TR("of_sep")+total+TR("apps_procesadas"))+'"><div class="act-barra-relleno'+(cancelando?" cancelling":"")+'" style="width:'+pct+'%"></div></div>';
    h+='<div class="act-progreso-txt">'+esc(comp+" / "+total+" apps")+(activo?"":TR("instaladas_suffix"))+"</div>";
  }
  if(activo){
    h+='<div class="mant-activo"><span class="mant-pulso"></span><span>'+TR("instalando_prefix")+esc(recNombreApp(est.actual)||"…")+"</span>"+
       (cancelando?'<span class="badge badge-warn">' + TR("act_stopping_app") + '</span>':'<span class="mant-tiempo">'+esc(fmtMmSs(est.transcurrida_s))+"</span>")+
       "</div>"+
       '<div class="act-detener-pie"><button class="btn btn-mini" id="btnRecDetener"'+(cancelando?" disabled":"")+">"+(cancelando?TR("deteniendo_ellipsis"):TR("detener_cola"))+"</button></div>";
  }else if(est.resultados&&est.resultados.length){
    const nOk=est.resultados.filter(r=>r.ok).length;
    const nErr=est.resultados.length-nOk;
    h+='<div class="mant-resultado"><span class="badge '+(nErr?"badge-warn":"badge-ok")+'">'+(cancelando?TR("cancelada"):TR("completada"))+"</span> "+esc(nOk+" de "+est.resultados.length+TRP("app_s_instaladas",est.resultados.length)+(nErr?" · "+nErr+TR("con_error"):"")+(cancelando?TR("cola_detenida_tras_la_app_en_curso"):""))+TR("punto_duracion")+esc(fmtMmSs(est.duracion_s))+"</div>";
    for(const r of est.resultados){
      h+='<div class="act-result"><span class="badge '+(r.ok?"badge-ok":"badge-err")+'">'+(r.ok?"OK":TR("fallo"))+'</span> <span class="act-result-id">'+esc(recNombreApp(r.id))+' ('+esc(r.id)+')</span> <span class="act-result-msg'+(r.ok?"":" fallo")+'">'+esc(r.error_tipo==="version_no_determinada"?TR("version_no_determinada"):(r.mensaje||""))+"</span></div>";
    }
  }
  if(est.error)h+='<div class="sistema-estado error">'+esc(TR("error_en_la_instalacion")+est.error)+"</div>";
  // v2.0.x: AMDNR Launcher se guarda DIRECTAMENTE en la raíz de Descargas
  // (<Descargas>\AMDNR-Launcher.exe, sin subcarpetas): aviso visible en el
  // resumen inferior con la ruta exacta + botón compacto «Abrir carpeta».
  if(RECOMENDADAS.instaladas&&RECOMENDADAS.instaladas.has("AMDNR")){
    const ruta=RECOMENDADAS.amdnrRuta||TR("tu_carpeta_de_descargas");
    h+='<div class="sistema-aviso rec-amdnr-aviso">'+
       '<span>' + TR("rec_amdnr_saved")+esc(ruta)+TR("rec_amdnr_saved_tail") + "</span>"+
       '<button class="btn btn-mini" id="btnRecAbrirCarpeta" type="button">'+esc(t("abrir_carpeta"))+'</button></div>';
  }
  return h;
}
// Enlaza el botón «Abrir carpeta» del aviso de AMDNR: el HTML de #recEstado
// se repinta (polling de la cola), así que hay que re-enlazar en cada pintado.
function recEnlazarAbrirCarpeta(raiz){
  const b=raiz&&raiz.querySelector?raiz.querySelector("#btnRecAbrirCarpeta"):null;
  if(b&&!b._amdnrEnlazado){
    b._amdnrEnlazado=true;
    b.addEventListener("click",()=>recAbrirCarpetaAmdnr());
  }
}
// POST /api/actualizaciones/amdnr/abrir_carpeta: el Explorador abre la raíz
// de Descargas con el .exe seleccionado (/select). Nunca lanza.
async function recAbrirCarpetaAmdnr(){
  try{
    await api("/api/actualizaciones/amdnr/abrir_carpeta",{});
  }catch(err){
    RECOMENDADAS.msg=TR("no_se_pudo_abrir_la_carpeta")+(err&&err.message?err.message:err);
    const viejo=$("recTarjeta");
    if(viejo&&TAB==="actualizaciones")viejo.replaceWith(renderRecomendadas());
  }
}
// Repinta SOLO el bloque de estado en vivo (lo usa el polling compartido).
function recActualizarEstado(){
  const z=$("recEstado");
  if(z)z.innerHTML=recEstadoHtml();
  recEnlazarAbrirCarpeta(z||document);
  const bd=$("btnRecDetener");
  if(bd)bd.addEventListener("click",()=>detenerColaAct());
}
// Tarjeta completa del catálogo (se añade con appendChild desde
// renderActualizaciones; los controles se enlazan por querySelector).
const RECCAT_TXT={"Navegadores":"reccat_navegadores","Juegos y streaming":"reccat_juegos","IA y Asistentes":"reccat_ia","Utilidades esenciales":"reccat_utilidades","Terminal y línea de comandos":"reccat_terminal","Desarrollo e IA":"reccat_desarrollo"};
const RECCAT_DESC={"Terminal y línea de comandos":"reccat_terminal_d"};
function recCatTxt(c){const k=RECCAT_TXT[c];return k?TR(k):(c||"");}
function recCatDesc(c){const k=RECCAT_DESC[c];if(k)return TR(k);return "";}
function renderRecomendadas(){
  const rec=RECOMENDADAS;
  const t=document.createElement("section");
  t.className="tarjeta"; t.id="recTarjeta";
  const cola=actColaActiva();
  const bloqueado=cola||rec.cargando;
  let h='<div class="sistema-cab"><div class="sistema-cab-izq"><h2>' + TR("rec_title") + '</h2>'+
    '<span class="sistema-contador" id="recContador">'+esc(recContador())+"</span></div>"+
    '<div class="sistema-cab-der"><button class="btn primario" id="btnRecInstalar"'+(bloqueado||!rec.sel.size?" disabled":"")+' title="' + esc(TR("rec_btn_tip")) + '">' + TR("rec_btn") + '</button></div></div>';
  if(rec.winget===false){
    h+='<div class="sistema-aviso">⚠ '+esc(rec.msg||TR("rec_winget_missing"))+"</div>";
  }else{
    h+='<div class="drv-aviso">' + TR("rec_catalog_note") + '</div>';
  }
  if(rec.msg&&rec.winget!==false)h+='<div class="sistema-estado'+(rec.msg.charAt(0)==="⚠"?" error":"")+'">'+esc(rec.msg)+"</div>";
  h+='<div id="recCategorias" class="rec-cats">';
  if(rec.cargando){
    h+='<div class="drv-vacio">' + TR("rec_loading") + '</div>';
  }else if(rec.winget===false){
    h+='<div class="drv-vacio">' + TR("rec_winget_nodrv") + '</div>';
  }else if(!rec.cats){
    h+='<div class="drv-vacio">'+esc(rec.msg||TR("rec_catalog_err"))+"</div>";
  }else{
    // v1.7.x: cuadrícula de mosaicos estilo Menú Inicio, con las secciones en
    // el orden pedido (Navegadores, Juegos y streaming, IA y Asistentes,
    // Utilidades esenciales, Terminal y línea de comandos, Desarrollo e IA).
    h+=recCatsOrdenadas().map(cat=>
      '<div class="rec-cat"><div class="rec-cat-titulo">'+esc(recCatTxt(cat.categoria))+"</div>"+
      (cat.descripcion?'<div class="rec-cat-desc">'+esc(RECCAT_DESC[cat.categoria]?TR(RECCAT_DESC[cat.categoria]):cat.descripcion)+"</div>":"")+
      '<div class="rec-grid">'+(cat.apps||[]).map(a=>recAppHtml(a,bloqueado)).join("")+"</div></div>").join("");
  }
  h+="</div>";
  h+='<div id="recEstado">'+recEstadoHtml()+"</div>";
  t.innerHTML=h;
  recEnlazarAbrirCarpeta(t);
  // SIEMPRE querySelector sobre la tarjeta nueva: la anterior (mismo id)
  // puede seguir en el DOM hasta el replaceWith del llamador.
  const btn=t.querySelector("#btnRecInstalar");
  if(btn)btn.addEventListener("click",()=>recInstalarSeleccionadas());
  const bd=t.querySelector("#btnRecDetener");
  if(bd)bd.addEventListener("click",()=>detenerColaAct());
  // Delegación: el clic en un mosaico conmuta la selección sin repintar la
  // tarjeta (se conserva el foco/scroll); el borde azul y el badge «✓» los
  // controla la clase .seleccionada y se actualiza el contador del botón
  // «Instalar seleccionadas (N)».
  const cats=t.querySelector("#recCategorias");
  if(cats)cats.addEventListener("click",ev=>{
    const tile=ev.target.closest("button.rec-tile");
    if(!tile||tile.disabled)return;
    const id=tile.dataset.recId;
    if(RECOMENDADAS.sel.has(id))RECOMENDADAS.sel.delete(id);
    else RECOMENDADAS.sel.add(id);
    tile.classList.toggle("seleccionada",RECOMENDADAS.sel.has(id));
    const cont=$("recContador");
    if(cont)cont.textContent=recContador();
    const b=t.querySelector("#btnRecInstalar");
    if(b){
      const n=RECOMENDADAS.sel.size;
      b.disabled=!n||actColaActiva();
      b.textContent=n?(TR("instalar_seleccionadas_pfx")+n+")"):TR("rec_btn");
    }
  });
  return t;
}
// Carga diferida del catálogo (GET /api/actualizaciones/recomendadas): una
// sola vez por sesión de pestaña; ante un error no se reintenta en bucle
// (msg≠null bloquea el reintento automático de renderActualizaciones).
async function cargarRecomendadas(){
  if(RECOMENDADAS.cargando)return;
  RECOMENDADAS.cargando=true; RECOMENDADAS.msg=null;
  try{
    // «winget list» del backend puede tardar hasta su timeout (60 s):
    // margen de 75 s para no abortar una detección legítima.
    const r=await apiGet("/api/actualizaciones/recomendadas",75000);
    RECOMENDADAS.winget=r.winget!==false;
    RECOMENDADAS.cats=r.ok?(r.categorias||[]):null;
    // v2.0.x: ruta exacta de AMDNR (raíz de Descargas) para el aviso inferior.
    RECOMENDADAS.amdnrRuta=r.amdnr_ruta||null;
    // Detección de apps ya instaladas: el backend combina la detección local
    // (AMDNR) con «winget list». v2.0.x: si winget list FALLÓ durante el
    // refresco (winget_fallo), se FUSIONA con la última detección conocida
    // en lugar de reemplazarla/vaciarla — así las píldoras «Instalada» no
    // desaparecen de golpe cuando winget tarda o falla.
    const previas=RECOMENDADAS.instaladas;
    if(Array.isArray(r.instaladas)){
      const nuevas=new Set(r.instaladas);
      if(r.winget_fallo&&previas)for(const id of previas)nuevas.add(id);
      RECOMENDADAS.instaladas=nuevas;
    }else if(r.winget_fallo&&previas){
      // Sin detección alguna y winget en fallo: se conserva la última conocida.
    }else{
      RECOMENDADAS.instaladas=null;
    }
    if(r.ok&&RECOMENDADAS.winget===false){
      RECOMENDADAS.msg=TR("rec_winget_err");
    }
  }catch(err){
    RECOMENDADAS.msg=TR("rec_catalog_err_pfx")+(err&&err.message?err.message:err);
  }finally{
    RECOMENDADAS.cargando=false;
    const viejo=$("recTarjeta");
    if(viejo&&TAB==="actualizaciones")viejo.replaceWith(renderRecomendadas());
  }
}
// Instala las apps marcadas (con confirmación previa que lista los nombres).
// Reutiliza la cola compartida: estado optimista en modo «install» + polling.
async function recInstalarSeleccionadas(){
  const rec=RECOMENDADAS;
  // v2.0.x: filtro DEFENSIVO: una app ya instalada (detectada en el equipo)
  // nunca se re-instala aunque su tesela estuviera marcada en sel.
  const ids=[...rec.sel].filter(id=>!(rec.instaladas&&rec.instaladas.has(id)));
  if(!ids.length||actColaActiva())return;
  const nombres=ids.map(id=>"· "+recNombreApp(id)+" ("+id+")").join("\n");
  if(!window.confirm(TR("se_instalaran")+ids.length+TRP("app_s_con_winget_ultima_version_oficial_en_silen",ids.length)+nombres+TR("continuar_2")))return;
  try{
    const r=await api("/api/actualizaciones/instalar",{ids});
    rec.msg=null;
    if(r.simulado){
      // DRY_RUN: el backend solo simuló (no se lanzó ningún instalador).
      rec.msg="✓ "+(r.mensaje||TR("simulacion_dry_run_no_se_instalo_nada"));
    }else{
      ACTUALIZACIONES.estado={activo:true,cancelando:false,actual:ids[0],
        completados:0,total:ids.length,resultados:[],salida:"",
        transcurrida_s:0,duracion_s:null,error:null,modo:"install"};
      RECOMENDADAS.ultimoInstal=ACTUALIZACIONES.estado;
      rec.sel.clear();
      iniciarPollAct();
    }
  }catch(err){
    const msg=String(err&&err.message?err.message:err);
    rec.msg=err.status===400||err.status===409?(TR("k")+msg):(TR("error_al_iniciar_la_instalacion")+msg);
  }
  const viejo=$("recTarjeta");
  if(viejo&&TAB==="actualizaciones"){
    viejo.replaceWith(renderRecomendadas());
    reemplazarTarjetaActProgreso();
  }
}

// ---- v1.4.0: Auditor de drivers y firmware (enlaces oficiales) --------------
// Tarjeta informativa de la pestaña «Actualizaciones» (debajo del bloque de
// winget, que NO se toca): una sola consulta LOCAL al inventario de hardware
// (GET /api/actualizaciones/drivers) y enlaces a portales OFICIALES del
// fabricante por componente. DSTForge nunca descarga ni flashea drivers/BIOS:
// aquí no hay instaladores de terceros ni descargas automáticas.
// La carga es BAJO DEMANDA (botón «Analizar hardware»): entrar en la pestaña
// no dispara ninguna petición de esta tarjeta.
const DRIVERS={datos:null,cargando:false,msg:null};
// El backend acota la consulta con 120 s; el AbortController da margen extra.
const DRIVERS_TIMEOUT_MS=140000;
// Badge de antigüedad del driver (clave -> clase; la etiqueta viene del
// backend: «Reciente», «Al día», «Antiguo (>18 m)», «Sin fecha»).
const DRVAGE_TXT={reciente:"drv_reciente",al_dia:"drv_al_dia",antiguo:"drv_antiguo",sin_fecha:"sin_fecha"};
function drvBadgeAntiguedad(item){
  const a=String((item&&item.antiguedad)||"sin_fecha");
  const txt=(DRVAGE_TXT[a]?TR(DRVAGE_TXT[a]):"")||((item&&item.antiguedad_txt)||TR("sin_fecha"));
  const cls={reciente:"badge-ok",al_dia:"badge-info",antiguo:"badge-warn",sin_fecha:"badge-muted"}[a]||"badge-muted";
  return '<span class="badge '+cls+'">'+esc(txt)+"</span>";
}
// Botón «Soporte oficial»/«Utilidad oficial»: solo si el resolvedor devolvió
// una URL https:// del catálogo cerrado (nunca espejos ni terceros) y siempre
// con target="_blank" rel="noopener noreferrer".
function drvBotonEnlace(item,etiqueta){
  const url=String((item&&item.enlace)||"");
  if(!/^https:\/\//.test(url))return "";
  // v2.0.x: WebView2 bloquea <a target="_blank">: el botón POSTea la URL al
  // backend (/api/actualizaciones/abrir_url), que la valida contra la
  // whitelist ESTRICTA del catálogo de portales oficiales y la abre con
  // ShellExecuteW (verbo «open») en el navegador predeterminado.
  return '<button class="btn btn-mini" data-drv-abrir="'+esc(url)+'" title="' + esc(TR("drv_open_tip")) + '">'+esc(etiqueta)+"</button>";
}
// Botón «Copiar modelo»: siempre disponible (aunque no haya enlace oficial,
// el usuario puede buscar él mismo el modelo en el portal del fabricante).
// `texto` es la cadena ÚTIL que se copia: modelo real + versión/firmware
// actuales (p. ej. «AMD Radeon RX 9060 XT | Driver 32.0.32029.2010
// (2026-11-17)»), no solo el nombre pelado.
function drvBotonCopiar(texto){
  const m=String(texto||"").trim();
  if(!m)return "";
  return '<button class="btn btn-mini" data-drv-copiar="'+esc(m)+'" title="'+esc(t("copiar_modelo"))+'">'+esc(t("copiar_modelo"))+"</button>";
}
// Fecha entre paréntesis para las cadenas de copiado (« (2026-11-17)»; «»
// si el componente no trae fecha).
function drvParteFecha(fecha){
  const s=String(fecha||"").trim();
  return s?(" ("+s+")"):"";
}
// Cadena útil de GPU / red / audio: <nombre real> | Driver <versión>
// (<fecha>). Para GPU se prefiere la versión comercial (Adrenalin/GeForce)
// sobre la WDDM; sin versión solo se copia el nombre.
function drvTextoDriver(item){
  const it=item||{};
  const nom=String(it.nombre||"").trim();
  const v=String(it.version_comercial||it.driver_version||"").trim();
  if(!v)return nom;
  return nom+" | Driver "+v+drvParteFecha(it.fecha);
}
// Cadena útil de placa base/BIOS: <fabricante> <modelo> | BIOS <versión>
// (<fecha>) — p. ej. «ASUSTeK COMPUTER INC. TUF GAMING B650-PLUS WIFI |
// BIOS 4004 (2026-09-15)».
function drvTextoPlaca(p){
  const it=p||{};
  const nom=[it.fabricante,it.modelo].filter(Boolean).join(" ").trim()||TR("placa_base");
  const b=String(it.bios_version||"").trim();
  if(!b)return nom;
  return nom+" | BIOS "+b+drvParteFecha(it.bios_fecha);
}
// Cadena útil de disco: <modelo> | Firmware <revisión>.
function drvTextoDisco(d){
  const it=d||{};
  const m=String(it.modelo||"").trim()||TR("disco");
  const f=String(it.firmware||"").trim();
  if(!f)return m;
  return m+" | Firmware "+f;
}
// Versiones + fecha + badge (filas de GPU, red y audio). La versión comercial
// (Adrenalin/GeForce) se destaca cuando existe; la WDDM se muestra debajo.
function drvMetaDriver(item){
  const vc=String((item&&item.version_comercial)||"").trim();
  const v=String((item&&item.driver_version)||"").trim();
  const f=String((item&&item.fecha)||"").trim();
  let h="";
  if(vc)h+='<span class="drv-version-comercial">'+esc(vc)+"</span>";
  if(v)h+='<span class="drv-version">'+esc(v)+"</span>";
  if(!vc&&!v)h+='<span class="drv-version">' + TR("drv_no_version") + '</span>';
  h+='<span class="drv-fecha">'+esc(f||TR("sin_fecha"))+"</span>"+drvBadgeAntiguedad(item);
  return h;
}
function drvFilaGpu(g){
  return '<div class="drv-fila"><div class="drv-fila-info">'+
    '<div class="drv-fila-nom">'+esc(g.nombre||TR("tarjeta_grafica"))+"</div>"+
    '<div class="drv-fila-meta">'+drvMetaDriver(g)+"</div></div>"+
    '<div class="drv-fila-acciones">'+drvBotonEnlace(g,t("soporte_oficial"))+drvBotonCopiar(drvTextoDriver(g))+"</div></div>";
}
// Red y audio: el título es el nombre REAL del hardware (Name) y la conexión
// de Windows (NetConnectionID: «Ethernet», «Wi-Fi») se muestra como etiqueta
// discreta junto al nombre —nunca lo reemplaza—.
function drvFilaRedAudio(d){
  const cx=String(d.conexion||"").trim();
  return '<div class="drv-fila"><div class="drv-fila-info">'+
    '<div class="drv-fila-nom">'+esc(d.nombre||TR("dispositivo"))+
    (cx?' <span class="drv-conexion" title="' + esc(TR("drv_win_connection_tip")) + '">'+esc(cx)+"</span>":"")+
    "</div>"+
    '<div class="drv-fila-meta">'+drvMetaDriver(d)+"</div></div>"+
    '<div class="drv-fila-acciones">'+drvBotonEnlace(d,t("soporte_oficial"))+drvBotonCopiar(drvTextoDriver(d))+"</div></div>";
}
// Placa base y BIOS: fabricante + modelo exacto, versión y fecha de BIOS y
// nota de precaución (flashear el BIOS es irreversible si algo falla).
function drvBloquePlacaBios(p){
  const titulo=[p.fabricante,p.modelo].filter(Boolean).join(" · ")||"Placa base";
  return '<div class="drv-fila"><div class="drv-fila-info">'+
    '<div class="drv-fila-nom">'+esc(titulo)+"</div>"+
    '<div class="drv-fila-meta"><span class="drv-version">BIOS: '+esc(p.bios_version||"—")+"</span>"+
    '<span class="drv-fecha">'+esc(p.bios_fecha||TR("sin_fecha"))+"</span></div>"+
    '<div class="drv-nota">' + TR("drv_bios_note") + '</div>'+
    "</div>"+
    '<div class="drv-fila-acciones">'+drvBotonEnlace(p,t("soporte_oficial"))+drvBotonCopiar(drvTextoPlaca(p))+"</div></div>";
}
// Almacenamiento: modelo, revisión de firmware e interfaz + «Utilidad oficial».
function drvFilaDisco(d){
  return '<div class="drv-fila"><div class="drv-fila-info">'+
    '<div class="drv-fila-nom">'+esc(d.modelo||TR("disco"))+"</div>"+
    '<div class="drv-fila-meta"><span class="drv-version">Firmware: '+esc(d.firmware||"—")+"</span>"+
    '<span class="drv-fecha">'+esc(d.interfaz||"—")+"</span></div></div>"+
    '<div class="drv-fila-acciones">'+drvBotonEnlace(d,t("utilidad_oficial"))+drvBotonCopiar(drvTextoDisco(d))+"</div></div>";
}
function drvSeccion(titulo,cuerpo){
  return '<div class="drv-seccion"><div class="drv-seccion-titulo">'+esc(titulo)+"</div>"+cuerpo+"</div>";
}
// Contenido de la tarjeta: estado de carga, error del backend o las secciones
// pobladas (GPU / placa+BIOS / red y audio / almacenamiento).
function renderDriversContenido(){
  if(DRIVERS.cargando)return '<div class="drv-vacio">' + TR("drv_loading") + '</div>';
  if(!DRIVERS.datos)return '<div class="drv-vacio">' + TR("drv_hint") + '</div>';
  if(!DRIVERS.datos.ok)return '<div class="drv-vacio">'+esc(TR("drv_inventory_err")+(DRIVERS.datos.error||TR("error_desconocido")))+"</div>";
  const c=DRIVERS.datos.componentes||{};
  const gpu=c.gpu||[],red=c.red||[],audio=c.audio||[],disk=c.almacenamiento||[];
  let h="";
  if(gpu.length)h+=drvSeccion(TR("drv_gpu"),gpu.map(drvFilaGpu).join(""));
  if(c.placa_bios)h+=drvSeccion(TR("drv_placa_bios"),drvBloquePlacaBios(c.placa_bios));
  if(red.length||audio.length)h+=drvSeccion(TR("drv_red_audio"),red.map(drvFilaRedAudio).join("")+audio.map(drvFilaRedAudio).join(""));
  if(disk.length)h+=drvSeccion(TR("drv_almacenamiento"),disk.map(drvFilaDisco).join(""));
  if(!h)return '<div class="drv-vacio">' + TR("drv_empty_inv") + '</div>';
  const res=DRIVERS.datos.resumen||{};
  const total=Number(res.total)||0;
  const antiguos=Number(res.antiguos)||0;
  h+='<div class="drv-resumen">'+esc(total+TRP("componente_s_inventariado_s",total)+(antiguos?" \u00b7 "+antiguos+TR("con_driver_antiguo_18_meses"):""))+"</div>";
  return h;
}
// Tarjeta completa: cabecera + botón «Analizar hardware», aviso informativo
// discreto y el contenido (se repinta entera con renderTabs(), como el resto).
function renderDriversAuditor(){
  const t=document.createElement("section");
  t.className="tarjeta"; t.id="drvTarjeta";
  let h='<div class="sistema-cab"><div class="sistema-cab-izq"><h2>' + TR("drv_title") + '</h2></div>'+
    '<div class="sistema-cab-der"><button class="btn btn-mini" id="btnDriversAnalizar"'+(DRIVERS.cargando?" disabled":"")+">"+(DRIVERS.cargando?TR("drv_analyzing"):TR("drv_analyze"))+"</button></div></div>";
  h+='<div class="drv-aviso">' + TR("drv_note") + '</div>';
  if(DRIVERS.msg)h+='<div class="sistema-estado error">'+esc(DRIVERS.msg)+"</div>";
  h+='<div id="drvContenido" class="drv-contenido">'+renderDriversContenido()+"</div>";
  t.innerHTML=h;
  // Delegación: el botón «Copiar modelo» vive dentro del innerHTML (no tiene
  // nodo propio), así que se enlaza por closest() como el resto de tarjetas.
  t.addEventListener("click",ev=>{
    // v2.0.x: «Soporte oficial»/«Utilidad oficial» -> POST /api/actualizaciones/abrir_url
    // (el backend valida la URL contra la whitelist del catálogo y la abre con
    // el navegador predeterminado; WebView2 no permite <a target="_blank">).
    const ab=ev.target.closest?ev.target.closest("button[data-drv-abrir]"):null;
    if(ab){
      const url=ab.getAttribute("data-drv-abrir")||"";
      if(!/^https:\/\//.test(url))return;
      const txt0=ab.textContent;
      ab.disabled=true; ab.textContent=TR("prog_abriendo");
      api("/api/actualizaciones/abrir_url",{url}).then(()=>{
        ab.disabled=false; ab.textContent=txt0;
      }).catch(err=>{
        ab.disabled=false; ab.textContent=txt0;
        DRIVERS.msg=TR("k")+((err&&err.message)?err.message:err);
        try{ if(TAB==="actualizaciones")renderTabs(); }catch(e){ /* nunca congelar */ }
      });
      return;
    }
    const b=ev.target.closest?ev.target.closest("button[data-drv-copiar]"):null;
    if(!b)return;
    const modelo=b.getAttribute("data-drv-copiar")||"";
    api("/api/copy_clipboard",{texto:modelo}).then(()=>{
      b.textContent=TR("copiado"); b.classList.add("copiado");
      setTimeout(()=>{b.textContent=TR("copiar_modelo");b.classList.remove("copiado");},1200);
    }).catch(()=>{ /* sin portapapeles: el usuario puede copiar a mano */ });
  });
  drvEnlazarBoton(t); // enlaza «Analizar hardware» en el DOM real
  return t;
}
// Consulta el inventario (bajo demanda, desde «Analizar hardware») y repinta.
// Blindada igual que cargarActualizaciones(): guarda de petición duplicada,
// AbortController y finally que SIEMPRE restaura `cargando=false` repintando.
async function cargarDrivers(){
  if(DRIVERS.cargando)return; // ya hay una consulta en curso
  DRIVERS.cargando=true; DRIVERS.msg=null;
  try{
    if(TAB==="actualizaciones")renderTabs();
    try{
      const r=await apiGet("/api/actualizaciones/drivers",DRIVERS_TIMEOUT_MS);
      if(r&&r.ok)DRIVERS.datos=r;
      else{ DRIVERS.datos=null; DRIVERS.msg=TR("k")+((r&&r.error)||TR("drv_inv_err2")); }
    }catch(err){
      if(err&&err.name==="AbortError"){
        DRIVERS.msg=TR("drv_timeout");
      }else{
        DRIVERS.msg=TR("drv_inv_err_hw")+(err&&err.message?err.message:err);
      }
    }
  }finally{
    DRIVERS.cargando=false;
    try{ if(TAB==="actualizaciones")renderTabs(); }
    catch(e){ /* el repintado nunca debe dejar la pestaña congelada */ }
  }
}
// Enlaza el botón «Analizar hardware» de la tarjeta (se busca dentro del
// propio <section> recién construido: todavía NO está insertado en el DOM,
// así que document.getElementById no lo vería).
function drvEnlazarBoton(t){
  const b=t&&t.querySelector?t.querySelector("#btnDriversAnalizar"):null;
  if(b&&!b._drvEnlazado){ b._drvEnlazado=true; b.addEventListener("click",()=>cargarDrivers()); }
}

// ---- Pestaña «Ajustes» (energía, puntos de restauración y tweaks) ----------
// Independiente del escaneo: se puede usar sin haber escaneado discos.
// Estado persistente: sobrevive a los re-renderizados (toggles, polling de
// puntos de restauración) sin repetir peticiones. Todos los banderos de
// carga vuelven a false en finally (nunca se congela la vista).
const AJUSTES={estado:null,cargandoEstado:false,restauracion:null,cargandoRest:false,
  // v2.0.x: el mensaje de éxito/error es POR TARJETA — msgEnergia («Energía y
  // arranque»), msgTweaks («Ajustes de Windows 11») y msgRest («Puntos de
  // restauración»). Antes un único AJUSTES.msg se pintaba duplicado en las
  // tarjetas de energía y de tweaks.
  msgEnergia:null,msgTweaks:null,msgRest:null,descPunto:"",pollTimer:null,pollActivo:false,
  ocupadoEnergia:null,ocupadoTweak:null,ocupadoRestaurar:false,
  // v2.3: perfiles rápidos (catálogo del backend) y exportar/importar
  // configuración (.json). importVista: {datos, incluirHist} del archivo
  // elegido pendiente de confirmar; ocupadoPerfil/ocupadoImport evitan dobles clics.
  msgConfig:null,msgPerfiles:null,perfiles:null,cargandoPerfiles:false,
  ocupadoPerfil:null,importVista:null,ocupadoImport:false};
// v1.7.0: limpiador opcional de bloatware AppX (catálogo CERRADO del
// backend). data:null = aún no se ha pulsado «Comprobar instaladas»; se
// carga solo a petición (Get-AppxPackage es costoso), nunca automáticamente.
const BLOAT={data:null,cargando:false,msg:null,msgStore:null,quitando:null,reinstalando:null};
// GUID del plan «Máximo rendimiento» (Ultimate Performance): si no está en
// la lista se ofrece el botón para desbloquearlo.
const AJ_GUID_ULTIMATE="e9a42b02-d5df-448d-aa00-03f14749eb61";
function renderAjustes(){
  const cont=$("contenido");
  cont.appendChild(renderAjustesEnergia());
  cont.appendChild(renderAjustesRestauracion());
  cont.appendChild(renderAjustesPerfiles());
  cont.appendChild(renderAjustesTweaks());
  cont.appendChild(renderAjustesBloatware());
  cont.appendChild(renderAjustesConfig());
  cont.appendChild(renderAjustesVersiones());
  cont.appendChild(renderAjustesDatos());
  // Carga diferida: solo si aún no se han cargado (evita repetir peticiones
  // al re-renderizar tras una acción). Los errores se guardan en el propio
  // estado: no producen bucles de reintento.
  if(!AJUSTES.estado&&!AJUSTES.cargandoEstado)cargarAjustesEstado();
  if(!AJUSTES.restauracion&&!AJUSTES.cargandoRest)cargarRestauracion();
  if(!AJUSTES.perfiles&&!AJUSTES.cargandoPerfiles)cargarPerfiles();
  if(!DATOS.info&&!DATOS.cargando)cargarDatosInfo();
  // Si quedaba una creación de punto en curso (p. ej. tras recargar la
  // página), se retoma el sondeo automáticamente.
  if(AJUSTES.pollActivo&&!AJUSTES.pollTimer)iniciarPollPunto();
}
function alAbrirAjustes(){
  if(!AJUSTES.estado&&!AJUSTES.cargandoEstado)cargarAjustesEstado();
  if(!AJUSTES.restauracion&&!AJUSTES.cargandoRest)cargarRestauracion();
  if(!AJUSTES.perfiles&&!AJUSTES.cargandoPerfiles)cargarPerfiles();
  if(!DATOS.info&&!DATOS.cargando)cargarDatosInfo();
}
async function cargarAjustesEstado(){
  if(AJUSTES.cargandoEstado)return; // ya hay una consulta en curso
  AJUSTES.cargandoEstado=true;
  try{ if(TAB==="ajustes")renderTabs(); }catch(e){ /* el repintado no debe congelar */ }
  try{
    AJUSTES.estado=await apiGet("/api/ajustes/estado",60000);
  }catch(err){
    AJUSTES.estado={ok:false,error:String(err&&err.message?err.message:err)};
  }finally{
    AJUSTES.cargandoEstado=false;
    try{ if(TAB==="ajustes")renderTabs(); }
    catch(e){ /* el repintado nunca debe dejar la pestaña congelada */ }
  }
}
async function cargarRestauracion(){
  if(AJUSTES.cargandoRest)return; // ya hay una consulta en curso
  AJUSTES.cargandoRest=true;
  try{ if(TAB==="ajustes")renderTabs(); }catch(e){ /* idem */ }
  try{
    AJUSTES.restauracion=await apiGet("/api/ajustes/restauracion",90000);
  }catch(err){
    AJUSTES.restauracion={ok:false,puntos:[],error:String(err&&err.message?err.message:err)};
  }finally{
    AJUSTES.cargandoRest=false;
    try{ if(TAB==="ajustes")renderTabs(); }
    catch(e){ /* idem */ }
  }
}
// ---- Tarjeta 1: Energía y arranque -----------------------------------------
const PLAN_TXT={"Equilibrado":"plan_equilibrado","Máximo rendimiento":"plan_maximo","Ahorro de batería":"plan_ahorro","Alto rendimiento":"plan_alto_rendimiento"};
function planTxt(n){const k=PLAN_TXT[n];return k?TR(k):(n||"");}
function renderAjustesEnergia(){
  const t=document.createElement("section");
  t.className="tarjeta"; t.id="ajustesEnergiaTarjeta";
  const cab=document.createElement("div"); cab.className="sistema-cab";
  const izq=document.createElement("div"); izq.className="sistema-cab-izq";
  const h2=document.createElement("h2"); h2.textContent=TR("energia_arranque");
  izq.appendChild(h2);
  const der=document.createElement("div"); der.className="sistema-cab-der";
  const bAct=document.createElement("button"); bAct.className="btn btn-mini";
  bAct.textContent=TR("actualizar");
  bAct.addEventListener("click",()=>{ AJUSTES.msgEnergia=null; cargarAjustesEstado(); });
  der.appendChild(bAct);
  cab.appendChild(izq); cab.appendChild(der);
  t.appendChild(cab);
  const est=AJUSTES.estado;
  if(AJUSTES.msgEnergia){
    const m=document.createElement("div");
    m.className="sistema-estado"+(AJUSTES.msgEnergia.charAt(0)==="⚠"?" error":"");
    m.textContent=AJUSTES.msgEnergia; t.appendChild(m);
  }
  if(AJUSTES.cargandoEstado&&!est){
    const p=document.createElement("div"); p.className="subtitulo";
    p.textContent=TR("consultando_los_planes_de_energia"); t.appendChild(p);
    return t;
  }
  if(!est||est.ok===false){
    const p=document.createElement("div");
    p.className="sistema-estado error";
    p.textContent=TR("no_se_pudo_leer_la_configuracion_de_energia")+
      ((est&&est.error)||TR("error_desconocido"));
    t.appendChild(p); return t;
  }
  const energia=est.energia||{};
  const planes=energia.planes||[];
  const bloqueado=!!AJUSTES.ocupadoEnergia;
  // Selector de plan de energía + activación al cambiar.
  const filaPlan=document.createElement("div"); filaPlan.className="barra-seleccion alm-ctrl";
  const lblPlan=document.createElement("label"); lblPlan.className="alm-lbl";
  lblPlan.textContent=TR("plan_de_energia"); lblPlan.htmlFor="ajustesPlanSel";
  const sel=document.createElement("select"); sel.id="ajustesPlanSel"; sel.className="alm-sel";
  for(const p of planes){
    const o=document.createElement("option"); o.value=p.guid;
    o.textContent=planTxt(p.nombre)||p.guid; sel.appendChild(o);
  }
  sel.value=energia.plan_activo||"";
  if(!planes.length){ sel.disabled=true; }
  sel.addEventListener("change",()=>cambiarPlanEnergia(sel.value,sel));
  const bUlt=document.createElement("button"); bUlt.className="btn btn-mini";
  bUlt.id="btnDesbloquearUltimate"; bUlt.textContent=TR("desbloquear_maximo_rendimiento");
  bUlt.title=TR("anade_el_plan_oculto_maximo_rendimiento_ultimate");
  // Si el plan ya existe (por GUID plantilla o por nombre: -duplicatescheme
  // crea un GUID nuevo, p. ej. «6010a62b-… (Ultimate Performance)»), el botón
  // NO desaparece: se deshabilita con texto claro para evitar duplicados.
  if(energia.ultimate_presente){
    bUlt.textContent=TR("maximo_rendimiento_disponible");
    bUlt.title=TR("el_plan_maximo_rendimiento_ultimate_performance");
  }
  bUlt.disabled=bloqueado||!!energia.ultimate_presente;
  bUlt.addEventListener("click",()=>desbloquearUltimate(bUlt));
  filaPlan.appendChild(lblPlan); filaPlan.appendChild(sel); filaPlan.appendChild(bUlt);
  t.appendChild(filaPlan);
  if(energia.error){
    const p=document.createElement("div"); p.className="subtitulo";
    p.textContent=TR("no_se_pudieron_listar_los_planes")+energia.error;
    t.appendChild(p);
  }
  // Hibernación: estado + tamaño real de hiberfil.sys + conmutación.
  const hib=est.hibernacion||{};
  const filaHib=document.createElement("div"); filaHib.className="barra-seleccion alm-ctrl";
  const txtHib=document.createElement("span"); txtHib.className="alm-lbl";
  const tam=hib.hiberfil_bytes!=null?(" ("+fmtBytes(hib.hiberfil_bytes)+")"):"";
  txtHib.textContent=TR("hibernacion")+(hib.activa?TR("activada"):TR("desactivada"))+tam;
  const bHib=document.createElement("button"); bHib.className="btn btn-mini";
  bHib.textContent=hib.activa?TR("desactivar_hibernacion"):TR("habilitar_hibernacion");
  bHib.disabled=bloqueado;
  bHib.addEventListener("click",()=>cambiarHibernacion(!hib.activa,bHib));
  filaHib.appendChild(txtHib); filaHib.appendChild(bHib);
  t.appendChild(filaHib);
  // Inicio rápido (HiberbootEnabled).
  const ir=est.inicio_rapido||{};
  const filaIr=document.createElement("div"); filaIr.className="barra-seleccion alm-ctrl";
  const txtIr=document.createElement("span"); txtIr.className="alm-lbl";
  txtIr.textContent=TR("inicio_rapido")+(ir.activado==null?TR("val_desconocido"):(ir.activado?TR("val_activado"):TR("val_desactivado")));
  const bIr=document.createElement("button"); bIr.className="btn btn-mini";
  bIr.textContent=ir.activado?TR("desactivar_inicio_rapido"):TR("activar_inicio_rapido");
  bIr.disabled=bloqueado;
  bIr.addEventListener("click",()=>cambiarInicioRapido(ir.activado?0:1,bIr));
  filaIr.appendChild(txtIr); filaIr.appendChild(bIr);
  t.appendChild(filaIr);
  if(est.admin===false){
    const nota=document.createElement("div"); nota.className="sistema-aviso";
    nota.textContent=TR("sin_privilegios_de_administrador_los_cambios_de");
    t.appendChild(nota);
  }
  return t;
}
async function cambiarPlanEnergia(guid,sel){
  if(!guid||AJUSTES.ocupadoEnergia)return;
  AJUSTES.ocupadoEnergia="plan"; sel.disabled=true;
  try{
    const r=await api("/api/ajustes/energia/plan",{guid});
    AJUSTES.msgEnergia=(r.ok?"✓ ":TR("k"))+(r.mensaje||r.error||"");
    await cargarAjustesEstado();
  }catch(err){
    AJUSTES.msgEnergia=TR("k")+(err&&err.message?err.message:String(err));
  }finally{
    AJUSTES.ocupadoEnergia=null;
    if(TAB==="ajustes")renderTabs();
  }
}
async function desbloquearUltimate(btn){
  if(AJUSTES.ocupadoEnergia)return;
  AJUSTES.ocupadoEnergia="ultimate"; btn.disabled=true; btn.textContent=TR("prog_desbloqueando");
  try{
    const r=await api("/api/ajustes/energia/desbloquear_maximo",{});
    AJUSTES.msgEnergia=(r.ok?"✓ ":TR("k"))+(r.mensaje||r.error||"");
    await cargarAjustesEstado();
  }catch(err){
    AJUSTES.msgEnergia=TR("k")+(err&&err.message?err.message:String(err));
  }finally{
    AJUSTES.ocupadoEnergia=null;
    if(TAB==="ajustes")renderTabs();
  }
}
async function cambiarHibernacion(habilitar,btn){
  if(AJUSTES.ocupadoEnergia)return;
  const tam=AJUSTES.estado&&AJUSTES.estado.hibernacion&&
    AJUSTES.estado.hibernacion.hiberfil_bytes;
  const tamTxt=tam!=null?(TR("ocupa_actualmente")+fmtBytes(tam)+
    (habilitar?TR("se_volvera_a_crear"):TR("se_liberara_al_desactivarla"))):".";
  if(!window.confirm((habilitar
    ?TR("se_habilitara_la_hibernacion_powercfg_h_on")
    :TR("se_desactivara_la_hibernacion_y_se_eliminara_c_h"))+
    tamTxt+TR("continuar_2")))return;
  AJUSTES.ocupadoEnergia="hibernacion"; btn.disabled=true;
  btn.textContent=TR("aplicando");
  try{
    const r=await api("/api/ajustes/energia/hibernacion",{habilitar});
    AJUSTES.msgEnergia=(r.ok?"✓ ":TR("k"))+(r.mensaje||r.error||"");
    await cargarAjustesEstado();
  }catch(err){
    AJUSTES.msgEnergia=TR("k")+(err&&err.message?err.message:String(err));
  }finally{
    AJUSTES.ocupadoEnergia=null;
    if(TAB==="ajustes")renderTabs();
  }
}
async function cambiarInicioRapido(valor,btn){
  if(AJUSTES.ocupadoEnergia)return;
  AJUSTES.ocupadoEnergia="inicioRapido"; btn.disabled=true; btn.textContent=TR("aplicando");
  try{
    const r=await api("/api/ajustes/energia/inicio_rapido",{valor});
    AJUSTES.msgEnergia=(r.ok?"✓ ":TR("k"))+(r.mensaje||r.error||"");
    await cargarAjustesEstado();
  }catch(err){
    AJUSTES.msgEnergia=TR("k")+(err&&err.message?err.message:String(err));
  }finally{
    AJUSTES.ocupadoEnergia=null;
    if(TAB==="ajustes")renderTabs();
  }
}
// ---- Tarjeta 2: Puntos de restauración --------------------------------------
function renderAjustesRestauracion(){
  const t=document.createElement("section");
  t.className="tarjeta"; t.id="ajustesRestauracionTarjeta";
  const cab=document.createElement("div"); cab.className="sistema-cab";
  const izq=document.createElement("div"); izq.className="sistema-cab-izq";
  const h2=document.createElement("h2"); h2.textContent=TR("rest_title");
  izq.appendChild(h2);
  const der=document.createElement("div"); der.className="sistema-cab-der";
  const bAct=document.createElement("button"); bAct.className="btn btn-mini";
  bAct.textContent=TR("actualizar");
  bAct.addEventListener("click",()=>{ AJUSTES.msgRest=null; cargarRestauracion(); });
  der.appendChild(bAct);
  cab.appendChild(izq); cab.appendChild(der);
  t.appendChild(cab);
  const sub=document.createElement("div"); sub.className="subtitulo";
  sub.textContent=TR("crea_y_consulta_los_puntos_de_restauracion_de_wi");
  t.appendChild(sub);
  if(AJUSTES.pollActivo){
    const act=document.createElement("div"); act.className="mant-activo";
    const pulso=document.createElement("span"); pulso.className="mant-pulso";
    const txt=document.createElement("span");
    txt.textContent=TR("creando_punto_de_restauracion");
    act.appendChild(pulso); act.appendChild(txt);
    t.appendChild(act);
  }
  if(AJUSTES.msgRest){
    const m=document.createElement("div");
    m.className="sistema-estado"+(AJUSTES.msgRest.charAt(0)==="⚠"?" error":"");
    m.textContent=AJUSTES.msgRest; t.appendChild(m);
  }
  // Input de descripción opcional + botón «Crear punto ahora».
  const fila=document.createElement("div"); fila.className="barra-seleccion alm-ctrl";
  const lbl=document.createElement("label"); lbl.className="alm-lbl";
  lbl.textContent=TR("descripcion_opcional"); lbl.htmlFor="ajustesDescPunto";
  const inp=document.createElement("input"); inp.id="ajustesDescPunto";
  inp.type="text"; inp.className="alm-input";
  inp.placeholder=TR("p_ej_antes_de_actualizar_drivers");
  inp.value=AJUSTES.descPunto;
  inp.disabled=AJUSTES.pollActivo;
  inp.addEventListener("input",()=>{ AJUSTES.descPunto=inp.value; });
  const btn=document.createElement("button"); btn.id="btnCrearPunto";
  btn.className="btn primario"; btn.textContent=TR("crear_punto_ahora");
  btn.disabled=AJUSTES.pollActivo;
  btn.addEventListener("click",()=>crearPuntoRestauracion(btn));
  // v2.0.x: el antiguo botón de la tarjeta «Punto de respaldo rápido» vive
  // ahora en esta barra de acciones (misma endpoint /api/ajustes/punto_restauracion).
  const btnRap=document.createElement("button"); btnRap.id="btnPuntoRapido";
  btnRap.className="btn"; btnRap.textContent=TR("respaldo_rapido");
  btnRap.title=TR("crea_en_un_clic_el_punto_dstforge_respaldo_tipo_mo");
  btnRap.disabled=AJUSTES.pollActivo;
  btnRap.addEventListener("click",()=>crearPuntoRapido(btnRap));
  fila.appendChild(lbl); fila.appendChild(inp); fila.appendChild(btn); fila.appendChild(btnRap);
  t.appendChild(fila);
  // Resumen del espacio de Protección del sistema.
  const rest=AJUSTES.restauracion;
  const resumen=document.createElement("div"); resumen.className="alm-resumen";
  if(AJUSTES.cargandoRest&&!rest){
    resumen.textContent=TR("consultando_los_puntos_de_restauracion");
  }else if(!rest||rest.ok===false){
    resumen.textContent=TR("no_se_pudieron_leer_los_puntos")+
      ((rest&&rest.error)||TR("error_desconocido"));
  }else{
    const esp=rest.espacio||{};
    const partes=[];
    if(esp.usado_bytes!=null)partes.push(TR("usado_2")+fmtBytes(esp.usado_bytes));
    if(esp.asignado_bytes!=null)partes.push(TR("asignado_2")+fmtBytes(esp.asignado_bytes));
    const sinDatos=partes.length?partes.join(" · ")
      :(rest.admin===true?TR("proteccion_sin_espacio_asignado")
        :TR("sin_datos_de_espacio_ejecuta_dstforge_como_adminis"));
    resumen.textContent=TR("proteccion_del_sistema")+sinDatos+
      TRP("puntos_disponibles_2",(rest.puntos||[]).length,{n:(rest.puntos||[]).length});
  }
  t.appendChild(resumen);
  // Tabla de puntos existentes: Nº | Fecha | Descripción.
  const tabla=document.createElement("table"); tabla.className="tabla-rest";
  const thead=document.createElement("thead");
  const hrow=document.createElement("tr");
  for(const c of [TR("n"),TR("fecha"),TR("descripcion")]){
    const th=document.createElement("th"); th.textContent=c; hrow.appendChild(th);
  }
  thead.appendChild(hrow); tabla.appendChild(thead);
  const tbody=document.createElement("tbody");
  const puntos=(rest&&rest.ok&&rest.puntos)||[];
  if(!puntos.length){
    const tr=document.createElement("tr");
    const td=document.createElement("td"); td.className="td-vacio";
    td.colSpan=3;
    td.textContent=AJUSTES.cargandoRest?TR("consultando"):TR("no_hay_puntos_de_restauracion_disponibles");
    tr.appendChild(td); tbody.appendChild(tr);
  }else{
    for(const p of puntos){
      const tr=document.createElement("tr");
      const tdN=document.createElement("td");
      tdN.textContent=p.numero==null?"—":String(p.numero);
      const tdF=document.createElement("td"); tdF.className="td-fecha";
      tdF.textContent=p.fecha||"—";
      const tdD=document.createElement("td"); tdD.textContent=p.descripcion||TR("sin_descripcion");
      tr.appendChild(tdN); tr.appendChild(tdF); tr.appendChild(tdD);
      tbody.appendChild(tr);
    }
  }
  tabla.appendChild(tbody); t.appendChild(tabla);
  return t;
}
async function crearPuntoRestauracion(btn){
  if(AJUSTES.pollActivo)return;
  btn.disabled=true; btn.textContent=TR("prog_creando");
  try{
    const r=await api("/api/ajustes/restauracion/crear",
                      {descripcion:AJUSTES.descPunto||""});
    if(r.ok){
      AJUSTES.msgRest=null; AJUSTES.pollActivo=true;
      iniciarPollPunto();
      if(TAB==="ajustes")renderTabs();
    }else{
      AJUSTES.msgRest=TR("k")+(r.mensaje||r.error||"");
      if(TAB==="ajustes")renderTabs();
    }
  }catch(err){
    AJUSTES.msgRest=TR("k")+(err&&err.message?err.message:String(err));
    if(TAB==="ajustes")renderTabs();
  }finally{
    btn.disabled=false; btn.textContent=TR("crear_punto_ahora");
  }
}
function iniciarPollPunto(){
  if(AJUSTES.pollTimer)return;
  AJUSTES.pollTimer=setInterval(tickPunto,2000);
}
function detenerPollPunto(){
  if(AJUSTES.pollTimer){ clearInterval(AJUSTES.pollTimer); AJUSTES.pollTimer=null; }
}
async function tickPunto(){
  let r;
  try{
    r=await apiGet("/api/ajustes/restauracion/estado");
  }catch(err){
    detenerPollPunto(); AJUSTES.pollActivo=false;
    AJUSTES.msgRest=TR("error_al_sondear_la_creacion_del_punto")+
      (err&&err.message?err.message:String(err));
    if(TAB==="ajustes")renderTabs();
    return;
  }
  const est=(r&&r.estado)||{};
  if(est.activo)return; // todavía crea: el próximo tick informará
  detenerPollPunto(); AJUSTES.pollActivo=false;
  AJUSTES.msgRest=(est.ok?"✓ ":TR("k"))+(est.mensaje||"");
  await cargarRestauracion(); // refresca la tabla con el punto nuevo
}
// ---- Punto «DSTForge Respaldo» de 1 clic (v2.0.x) -------------------------------
// v2.0.x: la tarjeta propia «Punto de respaldo rápido» se ELIMINÓ (era
// redundante): su botón «Respaldo rápido «DSTForge»» vive en la barra de
// acciones de «Puntos de restauración». Mismo endpoint POST
// /api/ajustes/punto_restauracion (CHECKPOINT COMPLETO: exige administrador —
// 403 limpio si no lo hay) y sondeo del progreso con la maquinaria existente
// (AJUSTES.pollActivo + iniciarPollPunto, GET /api/ajustes/restauracion/estado).
async function crearPuntoRapido(btn){
  if(AJUSTES.pollActivo)return;
  if(!window.confirm(TR("se_creara_el_punto_de_restauracion_dstforge_respal")))return;
  btn.disabled=true; btn.textContent=TR("prog_creando");
  try{
    const r=await api("/api/ajustes/punto_restauracion",{});
    if(r.ok){
      AJUSTES.msgRest=null; AJUSTES.pollActivo=true;
      iniciarPollPunto();
      if(TAB==="ajustes")renderTabs();
      return;
    }
    AJUSTES.msgRest=TR("k")+(r.mensaje||r.error||"");
    if(TAB==="ajustes")renderTabs();
  }catch(err){
    // v2.0.x: 403 con codigo explícito — «requiere_admin» (elevación) se
    // distingue de «origen_bloqueado»/«token_invalido» (gate CSRF).
    AJUSTES.msgRest=err&&err.status===403?mensajeError403(err):TR("k")+(err&&err.message?err.message:String(err));
    if(TAB==="ajustes")renderTabs();
  }finally{
    btn.disabled=false; btn.textContent=TR("respaldo_rapido_dstforge");
  }
}
// ---- Tarjeta 3: Ajustes de Windows 11 (reversibles) -------------------------
const TWEAK_I18N={
  telemetria_basica:{t:"tweak_telemetria_t",d:"tweak_telemetria_d"},
  busqueda_web:{t:"tweak_busqueda_web_t",d:"tweak_busqueda_web_d"},
  sugerencias_inicio:{t:"tweak_sugerencias_t",d:"tweak_sugerencias_d"},
  menu_contextual:{t:"tweak_menu_contextual_t",d:"tweak_menu_contextual_d"},
  modo_juego:{t:"tweak_modo_juego_t",d:"tweak_modo_juego_d"},
  hags:{t:"tweak_hags_t",d:"tweak_hags_d"},
  sin_publicidad_inicio:{t:"tweak_sin_publicidad_t",d:"tweak_sin_publicidad_d"},
  sin_historial_actividad:{t:"tweak_sin_historial_t",d:"tweak_sin_historial_d"},
  desactivar_copilot:{t:"tweak_copilot_t",d:"tweak_copilot_d"},
  desactivar_recall:{t:"tweak_recall_t",d:"tweak_recall_d"},
  reducir_efectos_visuales:{t:"tweak_efectos_t",d:"tweak_efectos_d"}
};
const TWEAK_CAT_KEYS={"Rendimiento":"cat_rendimiento","Privacidad":"cat_privacidad","Windows AI":"cat_windows_ai","Interfaz":"cat_interfaz"};
function tweakTxt(tw,campo){
  const m=tw&&TWEAK_I18N[tw.id];
  const k=m&&m[campo==="titulo"?"t":"d"];
  if(k)return TR(k);
  return (tw&&tw[campo])||"";
}
function renderAjustesTweaks(){
  const t=document.createElement("section");
  t.className="tarjeta solo-avanzado"; t.id="ajustesTweaksTarjeta";
  const cab=document.createElement("div"); cab.className="sistema-cab";
  const izq=document.createElement("div"); izq.className="sistema-cab-izq";
  const h2=document.createElement("h2"); h2.textContent=TR("tweaks_title");
  izq.appendChild(h2);
  const der=document.createElement("div"); der.className="sistema-cab-der";
  const bRest=document.createElement("button"); bRest.className="btn btn-mini";
  bRest.id="btnRestaurarTweaks"; bRest.textContent=TR("restaurar_valores_originales");
  bRest.title=TR("devuelve_todos_los_ajustes_al_estado_exacto_ante");
  bRest.disabled=AJUSTES.ocupadoRestaurar||AJUSTES.ocupadoTweak!=null;
  bRest.addEventListener("click",()=>restaurarTweaks(bRest));
  const bAct=document.createElement("button"); bAct.className="btn btn-mini";
  bAct.textContent=TR("actualizar");
  bAct.addEventListener("click",()=>{ AJUSTES.msgTweaks=null; cargarAjustesEstado(); });
  der.appendChild(bRest); der.appendChild(bAct);
  cab.appendChild(izq); cab.appendChild(der);
  t.appendChild(cab);
  const sub=document.createElement("div"); sub.className="subtitulo";
  sub.textContent=TR("cambios_practicos_y_reversibles_cada_ajuste_resp");
  t.appendChild(sub);
  if(AJUSTES.msgTweaks){
    const m=document.createElement("div");
    m.className="sistema-estado"+(AJUSTES.msgTweaks.charAt(0)==="⚠"?" error":"");
    m.textContent=AJUSTES.msgTweaks; t.appendChild(m);
  }
  const est=AJUSTES.estado;
  if(AJUSTES.cargandoEstado&&!est){
    const p=document.createElement("div"); p.className="subtitulo";
    p.textContent=TR("consultando_el_estado_de_los_ajustes"); t.appendChild(p);
    return t;
  }
  if(!est||est.ok===false){
    const p=document.createElement("div"); p.className="sistema-estado error";
    p.textContent=TR("no_se_pudo_leer_el_estado_de_los_ajustes")+
      ((est&&est.error)||TR("error_desconocido"));
    t.appendChild(p); return t;
  }
  const tweaks=est.tweaks||[];
  // v1.7.0: agrupar por categoria (Rendimiento, Privacidad, Windows AI, Interfaz);
  // categorias fuera de la lista van al final en orden alfabetico.
  const ORDEN_CATS=["Rendimiento","Privacidad","Windows AI","Interfaz"];
  const cats=ORDEN_CATS.filter(c=>tweaks.some(tw=>(tw.categoria||"Interfaz")===c));
  for(const extra of [...new Set(tweaks.map(tw=>tw.categoria||"Interfaz"))].sort()){
    if(!cats.includes(extra))cats.push(extra);
  }
  for(const cat of cats){
    const cabCat=document.createElement("div"); cabCat.className="ajuste-categoria";
    cabCat.textContent=TWEAK_CAT_KEYS[cat]?TR(TWEAK_CAT_KEYS[cat]):cat;
    t.appendChild(cabCat);
    for(const tw of tweaks){
      if((tw.categoria||"Interfaz")!==cat)continue;
      const fila=document.createElement("div"); fila.className="ajuste-fila";
      const info=document.createElement("div"); info.className="ajuste-info";
      const tit=document.createElement("div"); tit.className="ajuste-titulo";
      const nom=document.createElement("span"); nom.textContent=tweakTxt(tw,"titulo")||tw.id;
      tit.appendChild(nom);
      if(tw.requiere_reinicio==="sistema"){
        const b=document.createElement("span"); b.className="badge badge-warn";
        b.textContent=TR("requiere_reiniciar_el_sistema");
        b.title=TR("el_surte_efecto_tras_reiniciar_el_equipo");
        tit.appendChild(b);
      }else if(tw.requiere_reinicio==="explorer"){
        const b=document.createElement("span"); b.className="badge badge-info";
        b.textContent=TR("requiere_reiniciar_explorer");
        b.title=TR("reinicia_explorer_exe_para_que_surta_efecto");
        tit.appendChild(b);
      }
      if(tw.requiere_admin){
        const b=document.createElement("span"); b.className="badge badge-muted";
        b.textContent=TR("admin_badge");
        b.title=TR("escribir_esta_directiva_requiere_privilegios_de");
        tit.appendChild(b);
      }
      const desc=document.createElement("div"); desc.className="ajuste-desc";
      desc.textContent=tweakTxt(tw,"descripcion");
      info.appendChild(tit); info.appendChild(desc);
      const ctrl=document.createElement("div"); ctrl.className="ajuste-ctrl";
      const badge=document.createElement("span");
      // v1.7.0: badge simplificado — Aplicado / Por defecto
      if(tw.activado){ badge.className="badge badge-ok"; badge.textContent=TR("aplicado"); }
      else{ badge.className="badge badge-muted"; badge.textContent=TR("por_defecto"); }
      if(tw.respaldado){
        badge.title=TR("estado_original_respaldado_en_dstforge_tweaks_back");
      }
      const btn=document.createElement("button"); btn.className="btn btn-mini";
      btn.textContent=tw.activado?TR("desactivar"):TR("activar");
      btn.disabled=AJUSTES.ocupadoTweak!=null||AJUSTES.ocupadoRestaurar;
      btn.addEventListener("click",()=>toggleAjuste(tw.id,!tw.activado,btn));
      ctrl.appendChild(badge); ctrl.appendChild(btn);
      if(tw.id==="menu_contextual"){
        // v1.3: el menu contextual clasico requiere reiniciar Explorer para
        // surtir efecto; boton directo al Centro de Rescate (POST
        // /api/sistema/rescate con confirmacion).
        const bEx=document.createElement("button"); bEx.className="btn btn-mini";
        bEx.id="btnExplorerAhora";
        bEx.textContent=TR("reiniciar_explorer_ahora");
        bEx.title=TR("reinicia_explorer_exe_ya_para_que_el_menu_contex");
        bEx.disabled=AJUSTES.ocupadoTweak!=null||AJUSTES.ocupadoRestaurar||SISTEMA.ocupadoRescate;
        bEx.addEventListener("click",()=>reiniciarExplorerAjustes(bEx));
        ctrl.appendChild(bEx);
      }
      fila.appendChild(info); fila.appendChild(ctrl);
      t.appendChild(fila);
    }
  }
  if(est.admin===false){
    const nota=document.createElement("div"); nota.className="sistema-aviso";
    nota.textContent=TR("sin_privilegios_de_administrador_algunas_directi");
    t.appendChild(nota);
  }
  return t;
}
async function toggleAjuste(id,activar,btn){
  if(AJUSTES.ocupadoTweak||AJUSTES.ocupadoRestaurar)return;
  AJUSTES.ocupadoTweak=id;
  if(btn){ btn.disabled=true; btn.textContent=TR("aplicando"); }
  try{
    const r=await api("/api/ajustes/tweaks/toggle",{id,activar});
    AJUSTES.msgTweaks=(r.ok?"✓ ":TR("k"))+(r.mensaje||r.error||"");
    await cargarAjustesEstado(); // refresca el estado real de todos los ajustes
  }catch(err){
    // v2.0.x: error limpio POR AJUSTE — se nombra el ajuste concreto y se
    // distingue la causa con el `codigo` explícito del backend:
    //   requiere_admin   → el tweak escribe directivas en HKLM y exige
    //                      elevación (NO es un fallo de seguridad).
    //   origen_bloqueado → gate CSRF (Host/Origin/Content-Type); tampoco es
    //                      un problema de permisos.
    //   token_invalido   → sesión caducada: recargar la página.
    const tw=((AJUSTES.estado&&AJUSTES.estado.tweaks)||[]).find(x=>x&&x.id===id);
    const nom=(tw&&tweakTxt(tw,"titulo"))||id;
    const texto=String(err&&err.message?err.message:err);
    const cod=(err&&err.status===403&&err.datos)?err.datos.codigo:null;
    if(cod==="requiere_admin")AJUSTES.msgTweaks=TR("err_quote_open")+nom+TR("tweak_err_admin_tail")+texto;
    else if(cod==="origen_bloqueado")AJUSTES.msgTweaks=TR("err_quote_open")+nom+TR("peticion_rechazada_por_seguridad_origen_contenid");
    else if(cod==="token_invalido")AJUSTES.msgTweaks=TR("err_quote_open")+nom+TR("sesion_caducada_recarga_la_pagina_e_intentalo_de");
    else AJUSTES.msgTweaks=TR("err_quote_open")+nom+TR("tweak_err_tail")+texto;
  }finally{
    AJUSTES.ocupadoTweak=null;
    if(TAB==="ajustes")renderTabs();
  }
}
async function restaurarTweaks(btn){
  if(AJUSTES.ocupadoTweak||AJUSTES.ocupadoRestaurar)return;
  if(!window.confirm(TR("se_restauraran_los_valores_originales_de_todos_l")))return;
  AJUSTES.ocupadoRestaurar=true;
  if(btn){ btn.disabled=true; btn.textContent=TR("restaurando"); }
  try{
    const r=await api("/api/ajustes/tweaks/restaurar_todo",{});
    AJUSTES.msgTweaks=(r.ok?"✓ ":TR("k"))+(r.mensaje||r.error||"");
    await cargarAjustesEstado();
  }catch(err){
    AJUSTES.msgTweaks=TR("k")+(err&&err.message?err.message:String(err));
  }finally{
    AJUSTES.ocupadoRestaurar=false;
    if(TAB==="ajustes")renderTabs();
  }
}
// v1.3: «Reiniciar Explorer ahora» (junto al tweak «Menú contextual clásico de
// Windows 11»): lanza la acción del Centro de Rescate con confirmación y
// muestra el resultado en la propia tarjeta de Ajustes (AJUSTES.msgTweaks).
async function reiniciarExplorerAjustes(btn){
  if(SISTEMA.ocupadoRescate)return;
  if(!window.confirm(TR("mrc_reiniciar_explorer_c")))return;
  SISTEMA.ocupadoRescate="reiniciar_explorer";
  if(btn){ btn.disabled=true; btn.textContent=TR("reiniciando"); }
  try{
    const r=await api("/api/sistema/rescate",{accion:"reiniciar_explorer"});
    AJUSTES.msgTweaks=(r.ok?"✓ ":TR("k"))+(r.mensaje||r.error||"");
  }catch(err){
    AJUSTES.msgTweaks=TR("k")+(err&&err.message?err.message:String(err));
  }finally{
    SISTEMA.ocupadoRescate=null;
    if(TAB==="ajustes")renderTabs();
  }
}

// ---- v2.3: Tarjeta «Perfiles rápidos» (conjuntos reversibles de 1 clic) ----
// El catálogo CERRADO vive en el backend (PERFILES sobre TWEAKS): cada
// cambio se aplica vía toggle_tweak (respaldo automático) y «Restaurar
// valores originales» revierte el perfil desde dstforge_tweaks_backup.json.
async function cargarPerfiles(){
  if(AJUSTES.cargandoPerfiles)return; // ya hay una consulta en curso
  AJUSTES.cargandoPerfiles=true;
  try{
    AJUSTES.perfiles=await apiGet("/api/ajustes/perfiles",60000);
  }catch(err){
    AJUSTES.perfiles={ok:false,perfiles:[],error:String(err&&err.message?err.message:err)};
  }finally{
    AJUSTES.cargandoPerfiles=false;
    try{ if(TAB==="ajustes")renderTabs(); }catch(e){ /* el repintado no debe congelar */ }
  }
}
function renderAjustesPerfiles(){
  const t=document.createElement("section");
  t.className="tarjeta solo-avanzado"; t.id="ajustesPerfilesTarjeta";
  const cab=document.createElement("div"); cab.className="sistema-cab";
  const izq=document.createElement("div"); izq.className="sistema-cab-izq";
  const h2=document.createElement("h2"); h2.textContent=TR("perfiles_title");
  izq.appendChild(h2);
  const der=document.createElement("div"); der.className="sistema-cab-der";
  const bRest=document.createElement("button"); bRest.className="btn btn-mini";
  bRest.id="btnRestaurarTodosPerfiles";
  bRest.textContent=TR("restaurar_valores_originales");
  bRest.title=TR("devuelve_todos_los_ajustes_al_estado_exacto_ante");
  bRest.disabled=AJUSTES.ocupadoRestaurar||AJUSTES.ocupadoTweak!=null||AJUSTES.ocupadoPerfil!=null;
  // Enlace al restaurar ya existente (mismo flujo y confirmación que tweaks).
  bRest.addEventListener("click",()=>restaurarTweaks(bRest));
  der.appendChild(bRest);
  cab.appendChild(izq); cab.appendChild(der);
  t.appendChild(cab);
  const sub=document.createElement("div"); sub.className="subtitulo";
  sub.textContent=TR("perfiles_sub"); t.appendChild(sub);
  if(AJUSTES.msgPerfiles){
    const m=document.createElement("div");
    m.className="sistema-estado"+(AJUSTES.msgPerfiles.charAt(0)==="⚠"?" error":"");
    m.textContent=AJUSTES.msgPerfiles; t.appendChild(m);
  }
  const datos=AJUSTES.perfiles;
  if(AJUSTES.cargandoPerfiles&&!datos){
    const p=document.createElement("div"); p.className="subtitulo";
    p.textContent=TR("perfiles_cargando"); t.appendChild(p);
    return t;
  }
  if(!datos||datos.ok===false){
    const p=document.createElement("div"); p.className="sistema-estado error";
    p.textContent=TR("perfiles_err")+((datos&&datos.error)||TR("error_desconocido"));
    t.appendChild(p); return t;
  }
  const grid=document.createElement("div"); grid.className="perfiles-grid";
  for(const perfil of datos.perfiles||[]){
    grid.appendChild(renderTarjetaPerfil(perfil));
  }
  t.appendChild(grid);
  const nota=document.createElement("div"); nota.className="sistema-aviso";
  nota.style.marginTop="10px";
  nota.textContent=TR("perfiles_reversibilidad");
  t.appendChild(nota);
  return t;
}
function renderTarjetaPerfil(perfil){
  const c=document.createElement("div"); c.className="perfil-card";
  const cabP=document.createElement("div"); cabP.className="perfil-cab";
  const nom=document.createElement("div"); nom.className="perfil-nombre";
  nom.textContent=TR(perfil.nombre_i18n||perfil.id);
  cabP.appendChild(nom);
  if(perfil.requieren_admin>0){
    const b=document.createElement("span"); b.className="badge badge-warn";
    b.textContent=TR("perfil_requiere_admin");
    b.title=TR("perfil_admin_tip");
    cabP.appendChild(b);
  }
  c.appendChild(cabP);
  const desc=document.createElement("div"); desc.className="perfil-desc";
  desc.textContent=TR(perfil.descripcion_i18n||"");
  c.appendChild(desc);
  const st=document.createElement("div"); st.className="perfil-estado";
  st.textContent=TR("perfil_ya_activos",{n:perfil.ya_activos||0,t:perfil.total||0});
  c.appendChild(st);
  const ul=document.createElement("div"); ul.className="perfil-ajustes";
  for(const a of perfil.ajustes||[]){
    const fila=document.createElement("div"); fila.className="perfil-fila";
    const cumplido=(a.activo_actual===!!a.activar);
    const marca=document.createElement("span");
    marca.className="perfil-marca"+(cumplido?" ok":"");
    marca.textContent=cumplido?"\u2713":"\u25cb";
    fila.appendChild(marca);
    const nomTw=document.createElement("span"); nomTw.className="perfil-tw";
    // Título traducido del estado de tweaks si ya está cargado; si no, el id.
    const tw=((AJUSTES.estado&&AJUSTES.estado.tweaks)||[]).find(x=>x&&x.id===a.id);
    nomTw.textContent=(tw&&tw.titulo)||a.id;
    nomTw.title=(a.activar?TR("activar"):TR("desactivar"))+
      (a.requiere_admin?" — "+TR("perfil_requiere_admin"):"");
    fila.appendChild(nomTw);
    ul.appendChild(fila);
  }
  c.appendChild(ul);
  const btn=document.createElement("button"); btn.className="btn btn-mini primario";
  btn.id="btnPerfil"+String(perfil.id);
  btn.textContent=AJUSTES.ocupadoPerfil===perfil.id?TR("perfil_aplicando"):TR("perfil_aplicar");
  btn.disabled=AJUSTES.ocupadoPerfil!=null||AJUSTES.ocupadoTweak!=null||AJUSTES.ocupadoRestaurar;
  btn.addEventListener("click",()=>aplicarPerfil(perfil.id));
  c.appendChild(btn);
  return c;
}
async function aplicarPerfil(id){
  if(AJUSTES.ocupadoPerfil||AJUSTES.ocupadoTweak||AJUSTES.ocupadoRestaurar)return;
  const p=((AJUSTES.perfiles&&AJUSTES.perfiles.perfiles)||[]).find(x=>x&&x.id===id);
  const nombre=p?TR(p.nombre_i18n||id):id;
  if(!window.confirm(TR("perfil_confirmar",{nombre,n:(p&&p.total)||"?"})))return;
  AJUSTES.ocupadoPerfil=id;
  try{ if(TAB==="ajustes")renderTabs(); }catch(e){ /* el repintado no debe congelar */ }
  try{
    const r=await api("/api/ajustes/perfiles/aplicar",{id});
    let msg=(r.ok?"\u2713 ":TR("k"))+TR("perfil_ok",{n:r.aplicados||0});
    const omit=(r.omitidos_admin)||[];
    if(omit.length)msg+=" "+TR("cfg_omitidos_admin",{lista:omit.join(", ")});
    const errs=(r.errores)||[];
    if(errs.length)msg+=" "+TR("cfg_errores")+errs.join("; ");
    AJUSTES.msgPerfiles=msg;
    // Refresco del estado real: tweaks y perfiles (perfiles=null dispara la
    // recarga diferida del render).
    AJUSTES.perfiles=null;
    await cargarAjustesEstado();
  }catch(err){
    AJUSTES.msgPerfiles=TR("k")+TR("perfil_err")+String(err&&err.message?err.message:err);
    AJUSTES.perfiles=null;
  }finally{
    AJUSTES.ocupadoPerfil=null;
    try{ if(TAB==="ajustes")renderTabs(); }catch(e){ /* idem */ }
  }
}

// ---- v2.3: Tarjeta «Configuración y respaldo» (export/import .json) --------
// Export: GET /api/config/exportar (JSON versionado schema_version 1) →
// descarga dstforge_config.json. Import: selección de archivo + resumen con
// checkbox opcional de historial → POST /api/config/importar con flags.
async function exportarConfig(btn){
  if(btn){ btn.disabled=true; btn.textContent=TR("prog_exportando"); }
  try{
    const r=await fetch("/api/config/exportar");
    if(!r.ok){
      let mensaje="HTTP "+r.status;
      try{ const j=JSON.parse(await r.text()); if(j&&j.error)mensaje=j.error; }
      catch(e){ /* respuesta no JSON: se usa el mensaje genérico */ }
      throw new Error(mensaje);
    }
    const datos=await r.json();
    const blob=new Blob([JSON.stringify(datos,null,2)],{type:"application/json"});
    const nombre="dstforge_config.json";
    const a=document.createElement("a");
    if(typeof URL!=="undefined"&&URL.createObjectURL)a.href=URL.createObjectURL(blob);
    a.download=nombre;
    document.body.appendChild(a); a.click();
    if(a.remove)a.remove();
    if(typeof URL!=="undefined"&&URL.revokeObjectURL&&a.href){
      const href=a.href;
      setTimeout(()=>{ try{ URL.revokeObjectURL(href); }catch(e){} },2000);
    }
    AJUSTES.msgConfig="\u2713 "+TR("cfg_export_ok",{nombre});
  }catch(err){
    AJUSTES.msgConfig=TR("k")+TR("cfg_export_err")+String(err&&err.message?err.message:err);
  }finally{
    if(btn){ btn.disabled=false; btn.textContent=TR("cfg_exportar_btn"); }
    try{ if(TAB==="ajustes")renderTabs(); }catch(e){ /* el repintado no debe congelar */ }
  }
}
function renderAjustesConfig(){
  const t=document.createElement("section");
  t.className="tarjeta"; t.id="ajustesConfigTarjeta";
  const h2=document.createElement("h2"); h2.textContent=TR("cfg_title");
  t.appendChild(h2);
  const sub=document.createElement("div"); sub.className="subtitulo";
  sub.textContent=TR("cfg_sub"); t.appendChild(sub);
  if(AJUSTES.msgConfig){
    const m=document.createElement("div");
    m.className="sistema-estado"+(AJUSTES.msgConfig.charAt(0)==="⚠"?" error":"");
    m.textContent=AJUSTES.msgConfig; t.appendChild(m);
  }
  if(AJUSTES.importVista){ t.appendChild(renderPreviewImportacion()); return t; }
  const botones=document.createElement("div"); botones.className="barra-seleccion";
  botones.style.justifyContent="flex-start";
  const bExp=document.createElement("button"); bExp.className="btn btn-mini";
  bExp.id="btnExportarConfig"; bExp.textContent=TR("cfg_exportar_btn");
  bExp.disabled=AJUSTES.ocupadoImport;
  bExp.addEventListener("click",()=>exportarConfig(bExp));
  const bImp=document.createElement("button"); bImp.className="btn btn-mini";
  bImp.id="btnImportarConfig"; bImp.textContent=TR("cfg_importar_btn");
  bImp.disabled=AJUSTES.ocupadoImport;
  bImp.addEventListener("click",()=>seleccionarArchivoImportar());
  botones.appendChild(bExp); botones.appendChild(bImp);
  t.appendChild(botones);
  return t;
}
function seleccionarArchivoImportar(){
  const inp=document.createElement("input");
  inp.type="file"; inp.accept=".json";
  inp.id="importConfigArchivo";
  inp.style.display="none";
  inp.addEventListener("change",()=>leerArchivoImportar(inp));
  document.body.appendChild(inp);
  inp.click();
}
async function leerArchivoImportar(inp){
  const archivo=inp.files&&inp.files[0];
  if(inp.parentNode)inp.parentNode.removeChild(inp);
  if(!archivo)return;
  let datos;
  try{ datos=JSON.parse(await archivo.text()); }
  catch(e){
    AJUSTES.msgConfig=TR("k")+TR("cfg_import_invalid")+String(e&&e.message?e.message:e);
    try{ if(TAB==="ajustes")renderTabs(); }catch(e2){ /* idem */ }
    return;
  }
  // Validación estricta mínima en el cliente: el backend vuelve a validar.
  if(!datos||typeof datos!=="object"||Array.isArray(datos)||datos.schema_version!==1){
    AJUSTES.msgConfig=TR("k")+TR("cfg_import_invalid")+"schema_version 1";
    try{ if(TAB==="ajustes")renderTabs(); }catch(e2){ /* idem */ }
    return;
  }
  AJUSTES.importVista={datos,incluirHist:false};
  try{ if(TAB==="ajustes")renderTabs(); }catch(e){ /* idem */ }
}
function renderPreviewImportacion(){
  const v=AJUSTES.importVista;
  const wrap=document.createElement("div"); wrap.className="import-preview";
  const tit=document.createElement("div"); tit.className="import-preview-titulo";
  tit.textContent=TR("cfg_import_resumen"); wrap.appendChild(tit);
  const ul=document.createElement("div");
  const item=(s)=>{
    const d=document.createElement("div"); d.className="import-item";
    d.textContent="\u2022 "+s; ul.appendChild(d);
  };
  if(v.datos.ui_prefs&&typeof v.datos.ui_prefs==="object")item(TR("cfg_import_ui"));
  const tw=v.datos.tweaks&&typeof v.datos.tweaks==="object"&&!Array.isArray(v.datos.tweaks)
    ?Object.keys(v.datos.tweaks):[];
  if(tw.length)item(TRP("cfg_import_tw",tw.length,{n:tw.length}));
  const hist=Array.isArray(v.datos.historial)?v.datos.historial
    :(v.datos.historial&&typeof v.datos.historial==="object"?v.datos.historial:null);
  wrap.appendChild(ul);
  if(hist){
    // Checkbox OPCIONAL: el historial no se pisa sin querer (default del
    // backend: aplicar_historial=false).
    const lab=document.createElement("label"); lab.className="sel-todo";
    lab.style.marginTop="6px";
    const chk=document.createElement("input"); chk.type="checkbox";
    chk.className="chk-seguro"; chk.id="importIncluirHistorial";
    chk.checked=!!v.incluirHist;
    chk.addEventListener("change",()=>{ v.incluirHist=chk.checked; });
    lab.appendChild(chk);
    const txt=document.createElement("span");
    txt.textContent=TR("cfg_import_hist_chk",{n:Array.isArray(hist)?hist.length:0});
    lab.appendChild(txt);
    wrap.appendChild(lab);
  }
  const botones=document.createElement("div"); botones.className="barra-seleccion";
  botones.style.justifyContent="flex-start";
  const bOk=document.createElement("button"); bOk.className="btn btn-mini primario";
  bOk.id="btnImportarAplicar";
  bOk.textContent=AJUSTES.ocupadoImport?TR("aplicando"):TR("cfg_import_aplicar");
  bOk.disabled=AJUSTES.ocupadoImport;
  bOk.addEventListener("click",()=>aplicarImport());
  const bNo=document.createElement("button"); bNo.className="btn btn-mini";
  bNo.id="btnImportarDescartar"; bNo.textContent=TR("cfg_import_cancel");
  bNo.disabled=AJUSTES.ocupadoImport;
  bNo.addEventListener("click",()=>{
    AJUSTES.importVista=null;
    try{ if(TAB==="ajustes")renderTabs(); }catch(e){ /* idem */ }
  });
  botones.appendChild(bOk); botones.appendChild(bNo);
  wrap.appendChild(botones);
  return wrap;
}
async function aplicarImport(){
  const v=AJUSTES.importVista;
  if(!v||AJUSTES.ocupadoImport)return;
  AJUSTES.ocupadoImport=true;
  try{ if(TAB==="ajustes")renderTabs(); }catch(e){ /* el repintado no debe congelar */ }
  try{
    const cuerpo=Object.assign({},v.datos,{
      aplicar_ui_prefs:true,
      aplicar_tweaks:true,
      aplicar_historial:!!v.incluirHist
    });
    const r=await api("/api/config/importar",cuerpo);
    let msg=(r.ok?"\u2713 ":TR("k"))+TR("cfg_import_done",{
      ui:r.ui_prefs_aplicado?TR("cfg_si"):TR("cfg_no"),
      tw:TRP("cfg_import_tw_aplicados",r.tweaks_aplicados||0,{n:r.tweaks_aplicados||0}),
      hist:r.historial_importado?TR("cfg_si"):TR("cfg_no")
    });
    const omit=(r.tweaks_omitidos_admin)||[];
    if(omit.length)msg+=" "+TR("cfg_omitidos_admin",{lista:omit.join(", ")});
    const errs=(r.errores)||[];
    if(errs.length)msg+=" "+TR("cfg_errores")+errs.join("; ");
    AJUSTES.msgConfig=msg;
    AJUSTES.importVista=null;
    // Sincroniza las preferencias locales y la UI viva (idioma, tema…).
    try{ await cargarPreferencias(); aplicarPreferenciasUI(); }catch(e){ /* cosmético */ }
    // Refresco del estado real: tweaks y perfiles.
    AJUSTES.perfiles=null;
    await cargarAjustesEstado();
  }catch(err){
    AJUSTES.msgConfig=TR("k")+String(err&&err.message?err.message:err);
    AJUSTES.importVista=null;
  }finally{
    AJUSTES.ocupadoImport=false;
    try{ if(TAB==="ajustes")renderTabs(); }catch(e){ /* idem */ }
  }
}

// ---- v2.5: Tarjeta «Acerca de y actualizaciones» (comprobación MANUAL) -------
// El servidor consulta GitHub Releases SOLO cuando el usuario pulsa el botón
// (POST /api/app/comprobar_actualizacion: curl.exe con --max-time 10 y, si no
// existe, PowerShell Invoke-RestMethod con -TimeoutSec 12). NUNCA al arrancar
// ni en segundo plano: la promesa 100% offline por defecto se mantiene.
// «Abrir el Release» pasa por POST /api/app/abrir_release, que vuelve a
// validar la URL contra https://github.com/megatrondst/DSTForge/ antes de
// abrirla en el navegador predeterminado.
const VERSIONES={estado:null,ocupado:false,msgAbrir:null};
/// Versión de la app: se lee de /api/info (ya consultado al arrancar).
function versionActualApp(){
  const v=SISTEMA&&SISTEMA.info?SISTEMA.info.version:null;
  return (typeof v==="string"&&v)?v:null;
}
/// Formatea el `published_at` (RFC 3339) en el idioma activo; "" si no parsea.
function fmtPublicado(iso){
  if(!iso)return "";
  const d=new Date(iso);
  if(isNaN(d.getTime()))return "";
  try{ return d.toLocaleString(LOC_IDIOMA()); }catch(e){ return d.toLocaleString(); }
}
async function comprobarActualizaciones(btn){
  if(VERSIONES.ocupado)return;
  VERSIONES.ocupado=true; VERSIONES.msgAbrir=null;
  try{ if(TAB==="ajustes")renderTabs(); }catch(e){ /* el repintado no debe congelar */ }
  try{
    const r=await api("/api/app/comprobar_actualizacion",{});
    VERSIONES.estado=(r&&typeof r==="object")?r:{ok:false,error:TR("about_respuesta_inesperada")};
  }catch(err){
    VERSIONES.estado={ok:false,error:String(err&&err.message?err.message:err)};
  }finally{
    VERSIONES.ocupado=false;
    try{ if(TAB==="ajustes")renderTabs(); }catch(e){ /* idem */ }
  }
}
async function abrirRelease(url){
  if(!url)return;
  VERSIONES.msgAbrir=null;
  try{
    const r=await api("/api/app/abrir_release",{url:url});
    if(!(r&&r.ok))VERSIONES.msgAbrir="\u26a0 "+TR("about_abrir_err")+((r&&r.error)||"");
  }catch(err){
    VERSIONES.msgAbrir="\u26a0 "+TR("about_abrir_err")+String(err&&err.message?err.message:err);
  }
  try{ if(TAB==="ajustes")renderTabs(); }catch(e){ /* idem */ }
}
function renderAjustesVersiones(){
  const t=document.createElement("section");
  t.className="tarjeta"; t.id="ajustesVersionesTarjeta";
  const h2=document.createElement("h2"); h2.textContent=TR("about_title");
  t.appendChild(h2);
  const sub=document.createElement("div"); sub.className="subtitulo";
  sub.textContent=TR("about_sub"); t.appendChild(sub);

  // Versión instalada (local: no requiere red).
  const filaVer=document.createElement("div"); filaVer.className="sistema-cab";
  const lbl=document.createElement("div"); lbl.className="subtitulo";
  lbl.textContent=TR("about_version_lbl")+": ";
  const val=document.createElement("strong");
  val.textContent="v"+(versionActualApp()||"\u2014");
  filaVer.appendChild(lbl); filaVer.appendChild(val);
  t.appendChild(filaVer);
  if(!(SISTEMA&&SISTEMA.info&&SISTEMA.info.version)){
    // Sin /api/info aún: se pide una vez y se repinta (local, sin Internet).
    (async()=>{
      try{ SISTEMA.info=await apiGet("/api/info",8000); }
      catch(e){ /* se queda el guion largo */ }
      try{ if(TAB==="ajustes")renderTabs(); }catch(e2){ /* idem */ }
    })();
  }

  // Nota explícita de que NUNCA hay conexión automática.
  const nota=document.createElement("div"); nota.className="sistema-estado";
  nota.textContent=TR("about_offline_note"); t.appendChild(nota);

  const estado=VERSIONES.estado;
  if(estado){
    const caja=document.createElement("div");
    let texto,esError=false;
    if(estado.ok&&estado.hay_nueva){
      texto=TR("about_nueva",{version:estado.version_nueva||estado.tag||""});
      const fecha=fmtPublicado(estado.publicado_en||"");
      if(fecha)texto+=" — "+TR("about_nueva_publicada",{fecha});
    }else if(estado.ok){
      texto="\u2713 "+TR("about_al_dia");
    }else{
      texto="\u26a0 "+TR("about_error")+String(estado.error||"");
      esError=true;
    }
    caja.className="sistema-estado"+(esError?" error":"");
    caja.textContent=texto; t.appendChild(caja);
    // Abrir el Release: el backend ya validó la URL contra el repo oficial.
    if(estado.ok&&estado.url){
      const botones=document.createElement("div"); botones.className="barra-seleccion";
      botones.style.justifyContent="flex-start";
      const bAbrir=document.createElement("button"); bAbrir.className="btn btn-mini";
      bAbrir.id="btnAbrirRelease"; bAbrir.textContent=TR("about_abrir");
      bAbrir.addEventListener("click",()=>abrirRelease(estado.url));
      botones.appendChild(bAbrir);
      t.appendChild(botones);
    }
  }
  if(VERSIONES.msgAbrir){
    const m=document.createElement("div");
    m.className="sistema-estado"+(VERSIONES.msgAbrir.charAt(0)==="⚠"?" error":"");
    m.textContent=VERSIONES.msgAbrir; t.appendChild(m);
  }

  const botones=document.createElement("div"); botones.className="barra-seleccion";
  botones.style.justifyContent="flex-start";
  const bCheck=document.createElement("button"); bCheck.className="btn btn-mini primario";
  bCheck.id="btnComprobarActualizaciones";
  bCheck.textContent=VERSIONES.ocupado?TR("about_checking"):TR("about_check_btn");
  bCheck.disabled=VERSIONES.ocupado;
  bCheck.addEventListener("click",()=>comprobarActualizaciones(bCheck));
  botones.appendChild(bCheck);
  t.appendChild(botones);
  return t;
}

// ---- Tarjeta 3b: Limpiador opcional de bloatware (v1.7.0) ------------------
// Catálogo CERRADO en el backend (src-tauri/src/ajustes.rs, BLOATWARE_APPX): «Comprobar
// instaladas» lanza UNA sola llamada PowerShell (Get-AppxPackage) y «Quitar»
// desinstala UNA app con confirmación previa (se puede reinstalar desde la
// Microsoft Store). Nunca se toca nada fuera del catálogo: el backend
// devuelve 400 para ids ajenos (Edge WebView2, Microsoft Store, Seguridad de
// Windows y Calculadora están fuera por diseño).
const NOMBRES_BLOAT={
  "Microsoft.Copilot":"Copilot",
  "Microsoft.BingNews":"Bing News",
  "Microsoft.BingWeather":"Bing Weather",
  "Microsoft.Getstarted":"Get Started",
  "Microsoft.MicrosoftSolitaireCollection":"Microsoft Solitaire Collection",
  "Clipchamp.Clipchamp":"Clipchamp",
  "Microsoft.People":"People",
  "Microsoft.Todos":"Microsoft To Do"};
const BLOAT_I18N={"Microsoft.BingWeather":"bing_weather_clima","Microsoft.Getstarted":"get_started_consejos","Microsoft.People":"people_contactos"};
function bloatNombre(id){const k=BLOAT_I18N[id];if(k)return TR(k);return NOMBRES_BLOAT[id]||id;}
async function cargarBloatware(){
  if(BLOAT.cargando)return; // ya hay una consulta en curso
  BLOAT.cargando=true; BLOAT.msg=null; BLOAT.msgStore=null;
  try{
    BLOAT.data=await apiGet("/api/ajustes/bloatware",90000);
  }catch(err){
    BLOAT.data={ok:false,apps:[],
                error:String(err&&err.message?err.message:err)};
  }finally{
    BLOAT.cargando=false;
    try{ if(TAB==="ajustes")renderTabs(); }catch(e){ /* el repintado no debe congelar */ }
  }
}
function renderAjustesBloatware(){
  const t=document.createElement("section");
  t.className="tarjeta solo-avanzado"; t.id="ajustesBloatwareTarjeta";
  const cab=document.createElement("div"); cab.className="sistema-cab";
  const izq=document.createElement("div"); izq.className="sistema-cab-izq";
  const h2=document.createElement("h2");
  h2.textContent=TR("bloat_title");
  izq.appendChild(h2);
  const der=document.createElement("div"); der.className="sistema-cab-der";
  const bCheck=document.createElement("button"); bCheck.className="btn btn-mini";
  bCheck.id="btnComprobarBloatware";
  bCheck.textContent=BLOAT.cargando?TR("comprobando"):TR("comprobar_instaladas");
  bCheck.disabled=BLOAT.cargando||BLOAT.quitando!=null;
  bCheck.addEventListener("click",()=>cargarBloatware());
  der.appendChild(bCheck);
  cab.appendChild(izq); cab.appendChild(der);
  t.appendChild(cab);
  const sub=document.createElement("div"); sub.className="subtitulo";
  sub.textContent=TR("solo_apps_opcionales_de_un_catalogo_cerrado_copi");
  t.appendChild(sub);
  if(BLOAT.msg){
    const m=document.createElement("div");
    m.className="sistema-estado"+(BLOAT.msg.charAt(0)==="⚠"?" error":"");
    m.textContent=BLOAT.msg; t.appendChild(m);
  }
  if(BLOAT.msgStore){
    // v2.0.x: la reinstalación automática falló (o la app está retirada de la
    // Store): se ofrece la ficha oficial «ms-windows-store://» como plan B.
    const d=document.createElement("div"); d.className="sistema-aviso";
    d.textContent=TR("store_ficha_pref");
    const a=document.createElement("a"); a.href=BLOAT.msgStore;
    a.textContent=TR("abrir_ficha_oficial"); a.rel="noopener";
    d.appendChild(a); t.appendChild(d);
  }
  if(BLOAT.cargando&&!BLOAT.data){
    const p=document.createElement("div"); p.className="subtitulo";
    p.textContent=TR("store_consultando_appx"); t.appendChild(p);
    return t;
  }
  if(!BLOAT.data){
    const p=document.createElement("div"); p.className="subtitulo";
    p.textContent=TR("pulsa_comprobar_instaladas_para_ver_que_apps_del");
    t.appendChild(p); return t;
  }
  if(BLOAT.data.ok===false){
    const p=document.createElement("div"); p.className="sistema-estado error";
    p.textContent=TR("no_se_pudo_comprobar_las_apps_instaladas")+
      (BLOAT.data.error||TR("error_desconocido"));
    t.appendChild(p); return t;
  }
  const apps=BLOAT.data.apps||[];
  const instaladas=new Set(apps.map(a=>a.id));
  // v2.0.x: el catálogo ahora llega como ARRAY DE OBJETOS
  // {id, nombre, icono, store_id} (fuente de verdad del backend: nombre
  // legible, icono SVG real y ficha oficial de la Store). El mapa
  // NOMBRES_BLOAT queda solo como respaldo si el backend no manda catálogo.
  // El backend ya lo sirve ORDENADO con el comparador natural; aquí se
  // aplica además como doble seguridad (misma regla: letras A–Z, dígitos al
  // final) para el respaldo local y para cualquier catálogo sin ordenar.
  const catalogo=((Array.isArray(BLOAT.data.catalogo)&&BLOAT.data.catalogo.length)
    ?BLOAT.data.catalogo
    :Object.keys(NOMBRES_BLOAT).map(id=>({id:id,nombre:bloatNombre(id),icono:id+".svg",store_id:null})))
    .slice()
    .sort((a,b)=>ordenNaturalNombres(a&&a.nombre,b&&b.nombre));
  // v1.7.x: cuadrícula de mosaicos visuales (estilo Menú Inicio de Windows 11,
  // igual que «Instalar apps recomendadas»): emblema SVG en color característico,
  // nombre centrado y badge «Instalada» / «No instalada». Las instaladas llevan
  // el botón «Quitar» y las NO instaladas llevan «Reinstalar» (v2.0.x: winget
  // → Add-AppxPackage → ficha de Store como último recurso).
  const ocupado=BLOAT.quitando!=null||BLOAT.reinstalando!=null;
  const grid=document.createElement("div");
  grid.className="rec-grid bloat-grid"; grid.id="bloatGrid";
  grid.innerHTML=catalogo.map(app=>{
    const id=app.id;
    const nombre=app.nombre||bloatNombre(id);
    const instalada=instaladas.has(id);
    const info=apps.find(a=>a.id===id);
    const icono=app.icono||(id+".svg");
    const reinstalando=BLOAT.reinstalando===id;
    return '<div class="bloat-tile'+(instalada?"":" no-instalada")+'" data-bloat-id="'+esc(id)+'" title="'+
      esc(nombre+(info&&info.version?(TR("version")+info.version):"")+" · paquete "+id)+'">'+
      '<span class="rec-tile-ico">'+mosaicoSvg(id,nombre)+
        '<img class="rec-tile-img" src="/static/icons/'+esc(icono)+'" alt="'+esc(nombre)+
        '" width="36" height="36"></span>'+
      '<span class="rec-tile-nom">'+esc(nombre)+"</span>"+
      (instalada
        ?'<span class="badge badge-ok">'+esc(TR("instalada"))+'</span>'+
         '<button type="button" class="btn btn-mini bloat-quitar"'+(ocupado?" disabled":"")+
         ' title="'+esc(TR("store_desinstala_pref"))+esc(nombre)+TR("bloat_quitar_tail")
        :'<span class="badge badge-muted">'+esc(TR("no_instalada"))+'</span>'+
         '<button type="button" class="btn btn-mini bloat-reinstalar"'+((ocupado&&!reinstalando)?" disabled":"")+'>'+
         (reinstalando?TR("reinstalando"):TR("reinstalar"))+"</button>")+
      "</div>";
  }).join("");
  t.appendChild(grid);
  // Delegación: el botón «Quitar» desinstala UNA app y «Reinstalar» (v2.0.x)
  // la reinstala por winget/Add-AppxPackage, ambas con confirmación previa y
  // sin repintar toda la tarjeta.
  grid.addEventListener("click",ev=>{
    const bq=ev.target.closest("button.bloat-quitar");
    if(bq&&!bq.disabled){
      const tile=bq.closest(".bloat-tile");
      if(tile&&tile.dataset.bloatId)quitarBloatware(tile.dataset.bloatId,bq);
      return;
    }
    const br=ev.target.closest("button.bloat-reinstalar");
    if(!br||br.disabled)return;
    const tile=br.closest(".bloat-tile");
    if(tile&&tile.dataset.bloatId)reinstalarBloatware(tile.dataset.bloatId,br);
  });
  return t;
}
async function quitarBloatware(id,btn){
  if(BLOAT.quitando||BLOAT.reinstalando)return;
  const nombre=bloatNombre(id);
  if(!window.confirm(TR("desinstalar_quote")+nombre+TR("close_paren_pfx")+id+TR("bloat_confirm_tail")+
      TR("puedes_reinstalarla_en_cualquier_momento_con_rei")+
      TR("continuar")))return;
  BLOAT.quitando=id;
  if(btn){ btn.disabled=true; btn.textContent=TR("prog_quitando"); }
  try{
    const r=await api("/api/ajustes/bloatware/quitar",{id});
    BLOAT.msg=(r.ok?"✓ ":TR("k"))+(r.mensaje||r.error||"");
    if(r.ok)BLOAT.data=null; // la lista queda obsoleta: volver a comprobar
  }catch(err){
    BLOAT.msg=TR("k")+(err&&err.message?err.message:String(err));
  }finally{
    BLOAT.quitando=null;
    if(TAB==="ajustes")renderTabs();
  }
}
// v2.0.x: «Reinstalar» en tiles «No instalada» — cadena del backend:
// winget install → Add-AppxPackage -Register → ficha oficial de la Store
// (fallback_store_url «ms-windows-store://»). Al terminar, la lista de
// instaladas se refresco sola (auto-refresh con cargarBloatware).
async function reinstalarBloatware(id,btn){
  if(BLOAT.reinstalando||BLOAT.quitando)return;
  const entrada=(BLOAT.data&&Array.isArray(BLOAT.data.catalogo))
    ?BLOAT.data.catalogo.find(a=>a&&a.id===id):null;
  const nombre=(entrada&&entrada.nombre)||bloatNombre(id);
  if(!window.confirm(TR("reinstalar_quote")+nombre+TR("ejecucion_silenciosa_winget_registro_appx_ficha")))return;
  BLOAT.reinstalando=id; BLOAT.msg=null; BLOAT.msgStore=null;
  if(btn){ btn.disabled=true; btn.textContent=TR("reinstalando"); }
  try{
    const r=await api("/api/ajustes/bloatware/reinstalar",{id});
    BLOAT.msg=(r.ok?"✓ ":TR("k"))+(r.mensaje||r.error||"");
    // Ficha oficial de Store como plan B cuando winget/AppX no lograron
    // reinstalar (o la app está retirada de la Store).
    if(!r.ok&&r.fallback_store_url)BLOAT.msgStore=r.fallback_store_url;
    if(r.ok){ BLOAT.data=null; cargarBloatware(); } // auto-refresh del estado real
  }catch(err){
    BLOAT.msg=TR("k")+(err&&err.message?err.message:String(err));
    // El endpoint devuelve 500 con fallback_store_url en el cuerpo cuando la
    // reinstalación automática falla: se conserva el enlace oficial.
    if(err&&err.datos&&err.datos.fallback_store_url)BLOAT.msgStore=err.datos.fallback_store_url;
  }finally{
    BLOAT.reinstalando=null;
    if(TAB==="ajustes")renderTabs();
  }
}

// ---- Tarjeta 4: Datos y respaldos (v1.1; v1.6.0: visor de registro y
// «Deshacer todo») -------------------------------------------------------------
// Carpeta de datos activa (modo portable/AppData), apertura en el Explorador,
// exportación de respaldos a un .zip, visor compacto del registro de cambios
// (GET /api/datos/log) y deshacer global de todo lo que tocó DSTForge
// (POST /api/datos/deshacer_todo, con confirmación explícita).
// GET /api/datos/exportar_respaldos responde 404 con JSON claro cuando aún no
// hay respaldos: se muestra como aviso discreto, nunca como error de red.
const DATOS={info:null,cargando:false,msg:null,
             log:null,cargandoLog:false,logAbierto:false,deshaciendo:false};
async function cargarDatosInfo(){
  if(DATOS.cargando)return; // ya hay una consulta en curso
  DATOS.cargando=true;
  try{
    DATOS.info=await apiGet("/api/datos/info",15000);
  }catch(err){
    DATOS.info={ok:false,error:String(err&&err.message?err.message:err)};
  }finally{
    DATOS.cargando=false;
    try{ if(TAB==="ajustes")renderTabs(); }catch(e){ /* el repintado no debe congelar */ }
  }
}
function renderAjustesDatos(){
  const t=document.createElement("section");
  t.className="tarjeta"; t.id="ajustesDatosTarjeta";
  const h2=document.createElement("h2"); h2.textContent=TR("datos_respaldos");
  t.appendChild(h2);
  if(DATOS.msg){
    const m=document.createElement("div");
    m.className="sistema-estado"+(DATOS.msg.charAt(0)==="⚠"?" error":"");
    m.textContent=DATOS.msg; t.appendChild(m);
  }
  const info=DATOS.info;
  if(DATOS.cargando&&!info){
    const p=document.createElement("div"); p.className="subtitulo";
    p.textContent=TR("consultando_la_carpeta_de_datos"); t.appendChild(p);
    return t;
  }
  if(!info||info.ok===false){
    const p=document.createElement("div"); p.className="sistema-estado error";
    p.textContent=TR("no_se_pudo_leer_la_carpeta_de_datos")+
      ((info&&info.error)||TR("error_desconocido"));
    t.appendChild(p); return t;
  }
  const sub=document.createElement("div"); sub.className="subtitulo";
  sub.textContent=TR("log_historial_y_respaldos_de_dstforge_se_guardan_e");
  t.appendChild(sub);
  const fila=document.createElement("div"); fila.className="barra-seleccion alm-ctrl";
  const rutaInp=document.createElement("input"); rutaInp.className="ruta-input";
  rutaInp.id="datosRutaInput"; rutaInp.readOnly=true;
  rutaInp.value=String(info.ruta||"");
  fila.appendChild(rutaInp);
  const portable=info.modo==="portable";
  const badge=document.createElement("span");
  badge.id="datosBadgeModo";
  badge.className="badge "+(portable?"portable":"appdata");
  badge.textContent=portable?"Portable":"AppData";
  badge.title=portable
    ?TR("modo_portable_los_datos_viven_junto_al_ejecutabl")
    :TR("modo_appdata_los_datos_viven_en_localappdata_sys");
  fila.appendChild(badge);
  t.appendChild(fila);
  if(Array.isArray(info.archivos)&&info.archivos.length){
    const arch=document.createElement("div"); arch.className="subtitulo";
    arch.style.marginTop="8px";
    arch.textContent=TR("archivos_detectados")+info.archivos.join(" · ");
    t.appendChild(arch);
  }
  const botones=document.createElement("div"); botones.className="barra-seleccion";
  botones.style.justifyContent="flex-start";
  const bAbrir=document.createElement("button"); bAbrir.className="btn btn-mini";
  bAbrir.id="btnAbrirDatos"; bAbrir.textContent=TR("abrir_carpeta_de_datos");
  bAbrir.addEventListener("click",()=>abrirCarpetaDatos(bAbrir));
  const bExp=document.createElement("button"); bExp.className="btn btn-mini";
  bExp.id="btnExportarRespaldos"; bExp.textContent=TR("exportar_respaldos");
  bExp.addEventListener("click",()=>exportarRespaldos(bExp));
  // v1.7.0: respaldo post-formateo de la configuración de IA local (solo
  // configs JSON/MD, nunca modelos): .zip ligero + README de reinstalación.
  const bIa=document.createElement("button");
  bIa.className="btn btn-mini solo-avanzado";
  bIa.id="btnExportarEntornoIA";
  bIa.textContent=TR("ia_respaldar_config_btn");
  bIa.title=TR("zip_ligero_con_las_configs_json_md_de_opencode_y")
    +TR("nunca_modelos_gguf_readme_con_los_comandos_para")
    +"formatear Windows.";
  bIa.addEventListener("click",()=>exportarEntornoIA(bIa));
  const bLog=document.createElement("button"); bLog.className="btn btn-mini";
  bLog.id="btnVerRegistro"; bLog.textContent=DATOS.logAbierto?TR("ocultar_registro_de_cambios"):TR("ver_registro_de_cambios");
  bLog.addEventListener("click",()=>verRegistroCambios());
  const bDeshacer=document.createElement("button"); bDeshacer.className="btn btn-mini peligro";
  bDeshacer.id="btnDeshacerTodo";
  bDeshacer.textContent=DATOS.deshaciendo?TR("deshaciendo"):TR("deshacer_todo_lo_que_toco_dstforge");
  bDeshacer.disabled=!!DATOS.deshaciendo;
  bDeshacer.addEventListener("click",()=>deshacerTodoDstForge());
  botones.appendChild(bAbrir); botones.appendChild(bExp);
  botones.appendChild(bIa);
  botones.appendChild(bLog); botones.appendChild(bDeshacer);
  t.appendChild(botones);
  if(DATOS.logAbierto)t.appendChild(renderVisorRegistro());
  return t;
}
async function abrirCarpetaDatos(btn){
  if(btn)btn.disabled=true;
  try{
    await api("/api/datos/abrir_carpeta",{});
    DATOS.msg=TR("carpeta_de_datos_abierta_en_el_explorador");
  }catch(err){
    DATOS.msg=TR("no_se_pudo_abrir_la_carpeta")+(err&&err.message?err.message:err);
  }finally{
    if(btn)btn.disabled=false;
    try{ if(TAB==="ajustes")renderTabs(); }catch(e){ /* idem */ }
  }
}
async function exportarRespaldos(btn){
  if(btn){ btn.disabled=true; btn.textContent=TR("prog_exportando"); }
  try{
    const r=await fetch("/api/datos/exportar_respaldos");
    if(!r.ok){
      let mensaje=TR("no_se_pudieron_exportar_los_respaldos_http")+r.status+")";
      try{ const j=JSON.parse(await r.text()); if(j&&j.error)mensaje=j.error; }
      catch(e){ /* respuesta no JSON: se usa el mensaje genérico */ }
      throw new Error(mensaje);
    }
    const blob=await r.blob();
    let nombre="dstforge_respaldos.zip";
    const cd=String((r.headers&&r.headers.get?r.headers.get("Content-Disposition"):"")||"");
    const m=/filename="?([^";]+)"?/.exec(cd);
    if(m)nombre=m[1];
    const a=document.createElement("a");
    if(typeof URL!=="undefined"&&URL.createObjectURL)a.href=URL.createObjectURL(blob);
    a.download=nombre;
    document.body.appendChild(a); a.click();
    if(a.remove)a.remove();
    if(typeof URL!=="undefined"&&URL.revokeObjectURL&&a.href){
      const href=a.href;
      setTimeout(()=>{ try{ URL.revokeObjectURL(href); }catch(e){} },2000);
    }
    DATOS.msg="\u2713 "+TR("respaldos_exportados")+nombre+").";
  }catch(err){
    DATOS.msg=TR("k")+(err&&err.message?err.message:err);
  }finally{
    if(btn){ btn.disabled=false; btn.textContent=TR("exportar_respaldos"); }
    try{ if(TAB==="ajustes")renderTabs(); }catch(e){ /* idem */ }
  }
}
// v1.7.0: respaldo post-formateo de la configuración de IA local (OpenCode,
// presets y lanzadores de Strata). GET /api/datos/exportar_entorno_ia responde
// application/zip con SOLO configs JSON/MD (nunca modelos .gguf) + un
// README_RESTAURAR.txt; si no hay nada que respaldar devuelve 404 con JSON
// claro y se muestra como aviso discreto (mismo patrón que exportarRespaldos).
async function exportarEntornoIA(btn){
  if(btn){ btn.disabled=true; btn.textContent=TR("prog_respaldando"); }
  try{
    const r=await fetch("/api/datos/exportar_entorno_ia");
    if(!r.ok){
      let mensaje=TR("no_se_pudo_respaldar_la_config_de_ia_http")+r.status+")";
      try{ const j=JSON.parse(await r.text()); if(j&&j.error)mensaje=j.error; }
      catch(e){ /* respuesta no JSON: se usa el mensaje genérico */ }
      throw new Error(mensaje);
    }
    const blob=await r.blob();
    let nombre="dstforge_entorno_ia.zip";
    const cd=String((r.headers&&r.headers.get?r.headers.get("Content-Disposition"):"")||"");
    const m=/filename="?([^";]+)"?/.exec(cd);
    if(m)nombre=m[1];
    const a=document.createElement("a");
    if(typeof URL!=="undefined"&&URL.createObjectURL)a.href=URL.createObjectURL(blob);
    a.download=nombre;
    document.body.appendChild(a); a.click();
    if(a.remove)a.remove();
    if(typeof URL!=="undefined"&&URL.revokeObjectURL&&a.href){
      const href=a.href;
      setTimeout(()=>{ try{ URL.revokeObjectURL(href); }catch(e){} },2000);
    }
    DATOS.msg="\u2713 "+TR("config_ia_respaldada")+" ("+nombre+").";
  }catch(err){
    DATOS.msg=TR("k")+(err&&err.message?err.message:err);
  }finally{
    if(btn){ btn.disabled=false; btn.textContent=TR("ia_respaldar_config_btn"); }
    try{ if(TAB==="ajustes")renderTabs(); }catch(e){ /* idem */ }
  }
}
// v1.6.0: visor compacto del registro de cambios (últimas 200 líneas de
// dstforge_log.txt de la carpeta de datos activa) + «Abrir carpeta en AppData».
async function verRegistroCambios(){
  DATOS.logAbierto=!DATOS.logAbierto;
  try{ if(TAB==="ajustes")renderTabs(); }catch(e){ /* idem */ }
  if(!DATOS.logAbierto||DATOS.log||DATOS.cargandoLog)return; // ya pedido o cerrado
  DATOS.cargandoLog=true;
  try{ if(TAB==="ajustes")renderTabs(); }catch(e){ /* idem */ }
  try{
    DATOS.log=await apiGet("/api/datos/log",15000);
    if(DATOS.log&&DATOS.log.ok===false)throw new Error(DATOS.log.error||TR("error_del_servidor"));
  }catch(err){
    DATOS.log={ok:false,error:String(err&&err.message?err.message:err)};
  }finally{
    DATOS.cargandoLog=false;
    try{ if(TAB==="ajustes")renderTabs(); }catch(e){ /* idem */ }
  }
}
function renderVisorRegistro(){
  const wrap=document.createElement("div");
  wrap.className="datos-log-visor"; wrap.id="datosLogVisor";
  const cab=document.createElement("div"); cab.className="datos-log-cab";
  const tit=document.createElement("div"); tit.className="datos-log-titulo";
  tit.textContent=TR("log_titulo");
  cab.appendChild(tit);
  const bCerrar=document.createElement("button"); bCerrar.className="btn btn-mini";
  bCerrar.id="btnCerrarRegistro"; bCerrar.textContent=TR("cerrar");
  bCerrar.addEventListener("click",()=>verRegistroCambios());
  cab.appendChild(bCerrar);
  wrap.appendChild(cab);
  if(DATOS.cargandoLog){
    const p=document.createElement("div"); p.className="subtitulo";
    p.textContent=TR("cargando_registro"); wrap.appendChild(p); return wrap;
  }
  if(!DATOS.log||DATOS.log.ok===false){
    const p=document.createElement("div"); p.className="sistema-estado error";
    p.textContent=TR("no_se_pudo_leer_el_registro")+
      ((DATOS.log&&DATOS.log.error)||TR("error_desconocido"));
    wrap.appendChild(p); return wrap;
  }
  if(!DATOS.log.existe){
    const p=document.createElement("div"); p.className="subtitulo";
    p.textContent=TR("todavia_no_hay_registro_de_cambios_dstforge_aun_no");
    wrap.appendChild(p); return wrap;
  }
  const fila=document.createElement("div"); fila.className="datos-log-ruta";
  const inp=document.createElement("input"); inp.className="ruta-input";
  inp.id="datosLogRutaInput"; inp.readOnly=true;
  inp.value=String(DATOS.log.ruta||"");
  fila.appendChild(inp);
  const bAbrirApp=document.createElement("button"); bAbrirApp.className="btn btn-mini";
  bAbrirApp.id="btnLogAbrirAppData"; bAbrirApp.textContent=TR("abrir_carpeta_en_appdata");
  bAbrirApp.addEventListener("click",()=>abrirCarpetaDatos(bAbrirApp));
  fila.appendChild(bAbrirApp);
  const bCopiar=document.createElement("button"); bCopiar.className="btn btn-mini";
  bCopiar.id="btnLogCopiar"; bCopiar.textContent=TR("copiar_registro");
  bCopiar.addEventListener("click",()=>copiarRegistro(bCopiar));
  fila.appendChild(bCopiar);
  wrap.appendChild(fila);
  const pre=document.createElement("pre"); pre.className="datos-log-lineas";
  pre.id="datosLogLineas";
  const lineas=Array.isArray(DATOS.log.lineas)?DATOS.log.lineas:[];
  pre.textContent=lineas.length?lineas.join("\n"):TR("registro_vacio");
  wrap.appendChild(pre);
  return wrap;
}
// Copia el registro completo al portapapeles: clipboard API con fallback
// textarea+execCommand (contextos no seguros / sin permiso). Feedback breve.
async function copiarRegistro(btn){
  const lineas=(DATOS.log&&Array.isArray(DATOS.log.lineas))?DATOS.log.lineas:[];
  const texto=lineas.join("\n");
  let ok=false;
  try{ await navigator.clipboard.writeText(texto); ok=true; }
  catch(e){
    try{
      const ta=document.createElement("textarea");
      ta.value=texto; ta.style.position="fixed"; ta.style.top="0"; ta.style.opacity="0";
      document.body.appendChild(ta); ta.select();
      ok=document.execCommand("copy"); ta.remove();
    }catch(e2){ ok=false; }
  }
  btn.textContent=ok?TR("copiado"):TR("error_al_copiar_el_registro");
  setTimeout(()=>{ try{ if(btn.isConnected)btn.textContent=TR("copiar_registro"); }catch(e){ /* idem */ } },1400);
}
// v1.6.0: deshacer de un clic todo lo que DSTForge ha tocado (tweaks
// respaldados + entradas de inicio deshabilitadas), con confirmación explícita.
async function deshacerTodoDstForge(){
  if(DATOS.deshaciendo)return;
  if(!window.confirm(TR("se_restauraran_los_valores_originales_de_todos_l_2")))return;
  DATOS.deshaciendo=true;
  try{ if(TAB==="ajustes")renderTabs(); }catch(e){ /* idem */ }
  try{
    const r=await api("/api/datos/deshacer_todo",{});
    DATOS.msg=(r.ok?"✓ ":TR("k"))+(r.mensaje||r.error||"");
    await cargarDatosInfo();
  }catch(err){
    DATOS.msg=TR("k")+(err&&err.message?err.message:err);
  }finally{
    DATOS.deshaciendo=false;
    try{ if(TAB==="ajustes")renderTabs(); }catch(e){ /* idem */ }
  }
}

// ---- Aviso de caché coherente con la pestaña activa (v1.3) ----------------
// «datos en caché» solo tiene sentido en las pestañas que pintan el resultado
// del escaneo (resumen/apps/carpetas) y solo mientras RES siga siendo la caché
// (RES_CACHE=true la fija hidratarUltimoEscaneo). En limpieza/red/sistema/
// actualizaciones/ajustes se oculta para no sugerir que esos datos dependen
// del escaneo; al terminar un escaneo en vivo se limpia al instante.
const TABS_CON_CACHE=["resumen","apps","carpetas"];
function actualizarAvisoCache(){
  const av=$("avisoCache");
  if(!av)return;
  const mostrar=!!RES&&RES_CACHE&&TABS_CON_CACHE.indexOf(TAB)>=0;
  av.classList.toggle("oculto",!mostrar);
}
function limpiarAvisoCache(){
  const av=$("avisoCache");
  if(!av)return;
  av.textContent="";
  av.classList.add("oculto");
}
function renderTabs(){
  if(TAB!=="sistema"&&SISTEMA.procTimer)detenerAutoProcesos();
  const cont=$("contenido"); cont.innerHTML="";
  actualizarAvisoCache();
  document.querySelectorAll(".tab").forEach(b=>b.classList.toggle("activo",b.dataset.tab===TAB));
  // Los controles de escaneo de discos solo tienen sentido en las pestañas de
  // almacenamiento: se ocultan mientras la pestaña activa es «red», «sistema»,
  // «actualizaciones» o «ajustes».
  const accEscaneo=$("accionesEscaneo");
  if(accEscaneo)accEscaneo.classList.toggle("oculto",TAB==="red"||TAB==="sistema"||TAB==="actualizaciones"||TAB==="ajustes");
  if(TAB==="red"){ renderRed(); return; }
  if(TAB==="sistema"){ renderSistema(); return; }
  if(TAB==="actualizaciones"){ renderActualizaciones(); return; }
  if(TAB==="ajustes"){ renderAjustes(); return; }
  if(!RES)return;
  if(TAB==="resumen")renderResumen(RES);
  else if(TAB==="apps")renderApps(RES);
  else if(TAB==="carpetas"){
    renderCarpetas(RES);
    // Carga diferida del estado de pesados/duplicados (rutas sugeridas y
    // reanudación del sondeo si quedara algún análisis en curso).
    cargarEstadosAlm();
  }
  else renderLimpieza(RES);
}
function mostrarMensaje(msg,titulo){
  const cont=$("contenido"); cont.innerHTML="";
  const t=document.createElement("section"); t.className="tarjeta error-tarjeta";
  const h=document.createElement("h2"); h.textContent=titulo||TR("error_al_escanear");
  const p=document.createElement("div"); p.style.marginTop="8px"; p.textContent=msg;
  t.appendChild(h); t.appendChild(p); cont.appendChild(t);
}
let sondeo=null;
// ---- Estado coherente durante un escaneo (v1.1) ----------------------------
// Mientras hay un escaneo en curso los botones se deshabilitan y muestran el
// estado activo «Escaneando…»; la tarjeta vacía inicial («Pulsa Escanear…»)
// se reemplaza por un mensaje de progreso en curso para que la vista nunca
// mienta. Al terminar (o ante un error de lanzamiento) se restaura todo.
function txtScanBotones(id){
  return id==="btnCarpeta"?t("escanear_carpeta"):t("escanear_discos");
}
function escaneoBotonesEstado(escaneando){
  for(const id of ["btnDiscos","btnCarpeta"]){
    const b=$(id); if(!b)continue;
    b.disabled=!!escaneando;
    b.textContent=escaneando?t("escaneando"):txtScanBotones(id);
  }
}
function escaneoTarjetaProgreso(){
  const v=$("vacio");
  if(v)v.textContent=t("escaneo_en_curso");
}
function iniciarSondeo(){
  if(sondeo)return;
  escaneoBotonesEstado(true); escaneoTarjetaProgreso();
  $("progreso").classList.remove("oculto");
  $("tabs").classList.add("oculto");
  sondeo=setInterval(async()=>{
    const s=await apiGet("/api/status");
    if(s.running){
      $("estadoTxt").textContent=t("escaneo_progreso",{archivos:fmtNum(s.archivos),bytes:fmtBytes(s.bytes),actual:s.actual?" \u2014 "+s.actual:""});
      return;
    }
    clearInterval(sondeo); sondeo=null;
    $("progreso").classList.add("oculto");
    escaneoBotonesEstado(false);
    const r=await apiGet("/api/results");
    if(r.error){ mostrarMensaje(r.error); return; }
    // v1.3: el resultado es FRESCO (no caché): RES_CACHE=false y el aviso se
    // limpia y oculta al instante (renderTabs lo mantaría oculto de todos
    // modos, pero el texto no debe quedar colgado ni un segundo).
    if(r.listo&&r.resultado){ RES=r.resultado; RES_CACHE=false; limpiarAvisoCache(); SEL.clear(); LIMPIADO.clear(); AVISO_RESULTADO=null; VISTO.apps=15;VISTO.carpetas=15;VISTO.grandes=15; FILTRO.apps="";FILTRO.carpetas="";FILTRO.grandes=""; TAB="resumen"; $("tabs").classList.remove("oculto"); renderTabs(); }
  },700);
}
async function lanzar(modo,ruta){
  escaneoBotonesEstado(true); escaneoTarjetaProgreso();
  let r;
  try{ r=await api("/api/scan",{modo:modo,ruta:ruta||""}); }
  catch(err){ r={error:String(err&&err.message?err.message:err)}; }
  if(r.error){ mostrarMensaje(r.error); escaneoBotonesEstado(false); return; }
  iniciarSondeo();
}
document.querySelectorAll(".tab").forEach(b=>b.addEventListener("click",()=>{if(MODO_UI==="normal"&&b.classList&&b.classList.contains("solo-avanzado"))return;TAB=b.dataset.tab;if(TAB==="sistema")alAbrirSistema();if(TAB==="actualizaciones")alAbrirActualizaciones();renderTabs();}));
// Atajos de teclado (v1.0): Alt+1..Alt+8 cambia rápidamente entre pestañas en
// el orden del nav (Resumen, Limpieza, Sistema, Actualizaciones, Aplicaciones,
// Carpetas, Red, Ajustes). Se ignora cuando el foco está dentro de un <input>,
// <textarea> o elemento editable, para no interferir con la escritura; .click()
// reutiliza el manejador existente (incluida la carga diferida de «Sistema» y
// la consulta de estado de la cola de «Actualizaciones»).
document.addEventListener("keydown",ev=>{
  if(!ev.altKey||ev.ctrlKey||ev.metaKey)return;
  const m=/^Digit([1-8])$/.exec(ev.code||"");
  if(!m)return;
  const t=ev.target;
  if(t&&(t.tagName==="INPUT"||t.tagName==="TEXTAREA"||t.isContentEditable))return;
  const b=document.querySelectorAll(".tab")[Number(m[1])-1];
  if(b)b.click();
});
$("modalCancelar").addEventListener("click",()=>{$("modalFondo").classList.add("oculto");AVISO=null;});
// a11y: Escape cierra el modal igual que «Cancelar» (mismo efecto: oculta el
// fondo y limpia AVISO). Si el foco estaba dentro del modal, se devuelve al
// control que lo abre (#btnVaciarSel) cuando sigue en el documento.
document.addEventListener("keydown",(ev)=>{
  if(ev.key!=="Escape")return;
  const fondo=$("modalFondo");
  if(!fondo||fondo.classList.contains("oculto"))return;
  const dentro=fondo.contains(document.activeElement);
  fondo.classList.add("oculto");AVISO=null;
  if(dentro){const origen=$("btnVaciarSel");if(origen)origen.focus();}
});
$("modalConfirmar").addEventListener("click",async()=>{
  if(!AVISO||!RES)return;
  const btn=$("modalConfirmar"); btn.disabled=true; btn.textContent=t("vaciando");
  try{
    await ejecutarLimpieza(AVISO.map(r=>r.indice),null);
  }catch(err){
    // Ante cualquier error de red o de JavaScript se muestra al usuario
    // en lugar de quedarse el modal congelado en «Vaciando…».
    AVISO_RESULTADO=TR("error_al_limpiar")+(err&&err.message?err.message:String(err));
    renderTabs();
  }finally{
    $("modalFondo").classList.add("oculto"); AVISO=null;
    btn.disabled=false; btn.textContent=t("modal_confirmar");
  }
});
$("btnDiscos").addEventListener("click",()=>lanzar("discos",""));
$("btnCarpeta").addEventListener("click",()=>{
  const v=$("rutaCarpeta").value.trim();
  if(!v){ mostrarMensaje(TR("escribe_una_ruta_de_carpeta_primero"),TR("ruta_no_indicada")); return; }
  lanzar("carpeta",v);
});
// ---- Arranque instantáneo con la caché del último escaneo (v1.1) -----------
// Al abrir la app se consulta GET /api/ultimo_escaneo: si hay una instantánea
// guardada (dstforge_last_scan.json), la vista se hidrata al instante con un
// aviso discreto que deja claro que son datos en caché y que el usuario puede
// reescanear cuando quiera.
function fmtEdadCache(iso){
  const ms=Date.parse(String(iso||""));
  if(!isFinite(ms))return "";
  const min=Math.floor((Date.now()-ms)/60000);
  if(min<1)return t("cache_hace_menos_1min");
  if(min<60)return t("cache_hace",{n:fmtNum(min),u:"min"});
  const h=Math.floor(min/60);
  if(h<24)return t("cache_hace",{n:fmtNum(h),u:"h"});
  const d=new Date(ms);
  const pad=(n)=>String(n).padStart(2,"0");
  // v2.1 (I5): día/mes según el idioma activo (dd/mm/es, mm/dd/en).
  const fecha=IDIOMA==="en"
    ?pad(d.getMonth()+1)+"/"+pad(d.getDate())+"/"+d.getFullYear()
    :pad(d.getDate())+"/"+pad(d.getMonth()+1)+"/"+d.getFullYear();
  return t("cache_el",{fecha});
}
async function hidratarUltimoEscaneo(){
  let u=null;
  try{ u=await apiGet("/api/ultimo_escaneo",10000); }
  catch(e){ return; } // sin caché accesible: la app arranca como siempre
  if(!u||!u.disponible||!u.datos)return;
  RES=u.datos; RES_CACHE=true;
  $("tabs").classList.remove("oculto");
  renderTabs();
  const av=$("avisoCache");
  if(av){
    const edad=fmtEdadCache(u.timestamp);
    av.textContent=t("aviso_cache",{extra:edad?": "+edad:""});
    av.classList.remove("oculto");
  }
}
(async()=>{
  // v2.0.x: las 5 preferencias de UI se cargan PRIMERO del servidor (fuente
  // única de verdad compartida entre la instancia normal y la elevada) y se
  // aplican antes de hidratar vistas: idioma, posición de pestañas, tema y
  // modo UI ya pintan correctos en el primer render.
  await cargarPreferencias();
  aplicarPreferenciasUI();
  // v2.1 (I12): el banner de bienvenida se decide con la marca del servidor
  // (PREFS.bienvenida_vista), no con localStorage.
  crearBannerBienvenida();
  const s=await apiGet("/api/status");
  if(s.running){ iniciarSondeo(); return; }
  const r=await apiGet("/api/results");
  // v1.3: resultado persistido de un escaneo en vivo = datos FRESCOS (no
  // caché): el aviso de caché no se muestra.
  if(r.listo&&r.resultado){ RES=r.resultado; RES_CACHE=false; limpiarAvisoCache(); $("tabs").classList.remove("oculto"); renderTabs(); }
  else{ await hidratarUltimoEscaneo(); }
  // v2.0.x: auto-escaneo al arrancar. Se lee EXCLUSIVAMENTE de PREFS
  // (GET /api/ui/preferencias), nunca de localStorage; el flag en memoria
  // autoScanLanzado garantiza UN solo lanzamiento por instancia, aunque
  // exista caché reciente (dstforge_last_scan.json) o la instancia sea elevada.
  // Reutiliza exactamente el flujo del botón «Escanear todos los discos».
  if(PREFS.auto_escanear&&!autoScanLanzado){ autoScanLanzado=true; lanzar("discos",""); }
})();

// ---- Heartbeat: la pestaña viva --------------------------------------------
// El servidor cierra el proceso si deja de recibir señal (usuario cerró la
// pestaña). Se consulta cada 5 s; el margen del servidor es de 15 s.
(function(){
  function latido(){ fetch("/heartbeat",{cache:"no-store"}).catch(function(){}); }
  latido();
  setInterval(latido, 5000);
})();

// ---- Banner de bienvenida (v1.6.0, v2.1 I12) --------------------------------
// Se muestra SOLO la primera vez que se abre la app. v2.1 (I12): la marca vive
// en el servidor (ui_prefs.json, campo `bienvenida_vista`), NO en
// localStorage: así no se repite al elevar, porque la instancia elevada tiene
// data_directory propio. Se llama desde el arranque DESPUÉS de
// cargarPreferencias() (PREFS.bienvenida_vista ya leído del servidor). Todo el
// bloque va protegido: sin DOM real (tests) el banner simplemente no se crea.
function crearBannerBienvenida(){
  try{
    if(PREFS.bienvenida_vista)return;
    const main=document.querySelector("main");
    if(!main||typeof main.insertBefore!=="function")return;
    if(document.querySelector(".banner-bienvenida"))return; // ya pintado
    const b=document.createElement("div");
    b.className="banner-bienvenida";
    b.setAttribute("role","status");
    b.innerHTML='<div class="banner-bienvenida-texto"><strong data-i18n="banner_titulo">'+esc(TR("banner_titulo"))+'</strong> '+
      '<span data-i18n="banner_texto">'+esc(TR("banner_texto"))+'</span></div>';
    const cierre=document.createElement("button");
    cierre.className="btn btn-mini"; cierre.type="button"; cierre.textContent=TR("banner_entendido");
    cierre.setAttribute("data-i18n","banner_entendido");
    cierre.addEventListener("click",function(){
      PREFS.bienvenida_vista=true;
      guardarPreferencias({bienvenida_vista:true}); // fire-and-forget
      if(b.parentNode)b.parentNode.removeChild(b);
    });
    b.appendChild(cierre);
    main.insertBefore(b,main.firstChild);
  }catch(e){ /* el banner es cosmético: cualquier fallo se ignora */ }
}

// ---- Arranque del modo de interfaz Normal | Avanzado -------------------------
// v2.1 (I6): el arranque lee el modo SOLO de PREFS.modo_ui (cargado del
// servidor antes de pintar) y se cablean los botones de la píldora de la
// barra superior. Todo protegido: en entornos sin DOM real (tests) el bloque
// simplemente no hace efecto visible.
(function(){
  try{ aplicarModoUi(PREFS.modo_ui); }catch(e){ /* cosmético */ }
  try{
    document.querySelectorAll(".modo-ui-op").forEach(b=>{
      b.addEventListener("click",()=>{
        const m=(b.dataset&&b.dataset.modo)||(b.getAttribute&&b.getAttribute("data-modo"))||"avanzado";
        aplicarModoUi(m);
        // El modo se persiste en el servidor (ui_prefs.json) para que la
        // instancia elevada lo reciba al arrancar vía GET /api/ui/preferencias.
        guardarPreferencias({modo_ui:m});
      });
    });
  }catch(e){ /* cosmético */ }
})();

// ---- v2.0.x: popover de opciones (botón tuerca) ------------------------------
// Cableado de las 4 preferencias: cada cambio se aplica EN VIVO (sin recargar
// la página ni perder RES/SEL/TAB en memoria) y se persiste con un POST
// PARCIAL a /api/ui/preferencias (el backend conserva las claves ausentes).
(function(){
  try{
    const btn=$("btnOpciones"), pop=$("popoverOpciones");
    if(!btn||!pop)return;
    const abrir=(abierto)=>{
      pop.classList.toggle("oculto",!abierto);
      btn.classList.toggle("activo",abierto);
      btn.setAttribute("aria-expanded",abierto?"true":"false");
    };
    btn.addEventListener("click",(ev)=>{
      ev.stopPropagation();
      abrir(pop.classList.contains("oculto"));
    });
    // Cierre por clic fuera y por Escape.
    document.addEventListener("click",(ev)=>{
      if(pop.classList.contains("oculto"))return;
      if(pop.contains(ev.target)||btn.contains(ev.target))return;
      abrir(false);
    });
    document.addEventListener("keydown",(ev)=>{
      if(ev.key==="Escape"&&!pop.classList.contains("oculto")){ abrir(false); btn.focus(); }
    });
    // Idioma ES↔EN en vivo: repinta lo estático (data-i18n*) y la pestaña
    // activa desde RES en memoria; nunca se recarga la página.
    const segI=$("segIdioma");
    if(segI)segI.querySelectorAll(".popover-op").forEach(b=>{
      b.addEventListener("click",()=>{
        const v=b.getAttribute("data-idioma")==="en"?"en":"es";
        PREFS.idioma=v; IDIOMA=v;
        aplicarI18nEstatico();
        try{ renderTabs(); }catch(e){ /* sin datos de escaneo aún */ }
        // v2.1 (I4): la insignia/píldora de administrador de la topbar también
        // se repinta en el idioma nuevo (antes quedaba en el anterior).
        try{ pintarAdminTopbar(); }catch(e){ /* cosmético */ }
        sincronizarControlesOpciones();
        guardarPreferencias({idioma:v});
      });
    });
    // Posición de pestañas: arriba ↔ barra lateral izquierda (clase de body).
    const segP=$("segPosicion");
    if(segP)segP.querySelectorAll(".popover-op").forEach(b=>{
      b.addEventListener("click",()=>{
        const v=b.getAttribute("data-posicion")==="izquierda"?"izquierda":"arriba";
        PREFS.posicion_pestanas=v;
        try{ document.body.classList.toggle("nav-izquierda",v==="izquierda"); }catch(e){}
        sincronizarControlesOpciones();
        guardarPreferencias({posicion_pestanas:v});
      });
    });
    // Transparencia: tema sólido en vivo (clase de body) + el servidor aplica
    // o quita el Acrylic de DWM sobre la ventana real (HWND compartido).
    const ct=$("chkTransparencia");
    if(ct)ct.addEventListener("change",()=>{
      PREFS.transparencia=!!ct.checked;
      try{ document.body.classList.toggle("sin-transparencia",!PREFS.transparencia); }catch(e){}
      guardarPreferencias({transparencia:PREFS.transparencia});
    });
    // Auto-escaneo al iniciar: se persiste y se leerá del servidor en el
    // próximo arranque (la instancia normal Y la elevada).
    const ca=$("chkAutoEscanear");
    if(ca)ca.addEventListener("change",()=>{
      PREFS.auto_escanear=!!ca.checked;
      guardarPreferencias({auto_escanear:PREFS.auto_escanear});
    });
    // v2.5: minimizar a la bandeja. El servidor crea/oculta el icono EN VIVO
    // (mismo en_hilo_principal que el Acrylic): no hace falta reiniciar nada.
    const cb=$("chkMinimizarBandeja");
    if(cb)cb.addEventListener("change",()=>{
      PREFS.minimizar_a_bandeja=!!cb.checked;
      sincronizarControlesOpciones();
      guardarPreferencias({minimizar_a_bandeja:PREFS.minimizar_a_bandeja});
    });
  }catch(e){ /* el popover es cosmético: nunca romper el arranque */ }
})();

// ---- v2.0.x: estado de administrador en la topbar (arranque) -----------------
// Consulta única GET /api/info al cargar la página: pinta la insignia
// «Administrador» (es_admin===true) o el botón «Modo administrador»
// (es_admin===false). Al abrir la pestaña Sistema se vuelve a consultar.
(async()=>{
  try{ SISTEMA.info=await apiGet("/api/info",10000); }
  catch(e){ SISTEMA.info={admin:null,es_admin:null}; }
  pintarAdminTopbar();
})();
