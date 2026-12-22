"use strict";
// DSTForge — núcleo compartido (estado global, preferencias UI, i18n y helpers comunes).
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
const I18N=(typeof globalThis!=="undefined"&&globalThis.I18N)||{es:{},en:{}};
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
/// v2.2 lote 7 (i18n real del backend): si `datos` trae un `codigo`
/// máquina-legible, se traduce con la clave `be_<codigo>` del diccionario
/// activo interpolando `datos.params`; si no existe la clave (o no hay código),
/// se devuelve `fallback` (el `error`/`mensaje` en español del backend).
function traducirBackend(datos,fallback){
  try{
    if(datos&&typeof datos==="object"&&typeof datos.codigo==="string"){
      const clave="be_"+datos.codigo;
      const dic=I18N[IDIOMA]||I18N.es;
      if(dic[clave]!==undefined||I18N.es[clave]!==undefined){
        return TR(clave,datos.params||undefined);
      }
    }
  }catch(e){ /* cosmético: siempre el fallback */ }
  return fallback;
}
async function api(ruta,cuerpo){
  const ctrl=new AbortController();
  const t=setTimeout(()=>ctrl.abort(),60000); // timeout de 60 s
  try{
    const r=await fetch(ruta,{method:"POST",headers:{"Content-Type":"application/json","X-Session-Token":TOKEN},body:JSON.stringify(cuerpo||{}),signal:ctrl.signal});
    const texto=await r.text();
    let datos;
    try{ datos=JSON.parse(texto); }
    catch(e){ throw new Error(TR("http_invalida")+r.status+")"); }
    if(!r.ok){ const e=new Error(traducirBackend(datos,datos.error||("Error HTTP "+r.status))); e.status=r.status; e.datos=datos; throw e; }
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
// v2.2 lote 7: `err.message` puede venir YA traducido vía `be_<codigo>`
// (traducirBackend en api()); los prefijos de abajo se acumulan UNA sola vez
// sobre el texto traducido (nunca se duplican).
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
