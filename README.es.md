<div align="center">

<img src="resources/logo.svg" width="112" height="112" alt="Logotipo de ArgusX">

# ArgusX

**Administrador de tareas nativo de Windows rápido, enfocado y para usuarios avanzados**

[简体中文](README.md) · [繁體中文](README.zh-TW.md) · [English](README.en.md) · **Español** · [Deutsch](README.de.md) · [日本語](README.ja.md) · [한국어](README.ko.md) · [Français](README.fr.md) · [Русский](README.ru.md)

[![Plataforma](https://img.shields.io/static/v1?label=Plataforma&message=Windows+10+%2F+11+(x64+%C2%B7+ARM64)&color=0078D4)](#system-requirements)
[![Licencia](https://img.shields.io/static/v1?label=Licencia&message=AGPL-3.0-or-later&color=A42E2B&logo=gnu&logoColor=white)](LICENSE)

[Funciones](#features) · [Descarga](#download) · [Compilar desde el código fuente](#build-from-source) · [Atajos de teclado](#keyboard-shortcuts) · [Documentación](#documentation)

</div>

<br>

<img src="docs/images/screenshot-en-black.png" width="1000" alt="Página de procesos de ArgusX con el tema OLED negro puro, grupos de aplicaciones, resumen de recursos superior y detalles del proceso.">

<br>

**ArgusX** es un administrador de tareas nativo de Windows centrado en diagnóstico del sistema y control de procesos rápido y depurado, derivado y evolucionado del proyecto de código abierto [Argus](https://github.com/Ray-lea/Argus) (`AGPL-3.0-or-later`). Construido en Rust sobre API nativas de Windows y componentes nativos de GPUI Kit, mantiene bajo consumo y altas tasas de fotogramas mientras añade gobernanza de planificación, análisis de latencia DPC/ISR, diagnóstico de VRAM, limpieza y guardia de memoria, tiempos de memoria, coordinación con XLST-ACE, un inspector de procesos 4 en 1 y un gestor de inicio en tres secciones.

## ✨ Funciones

### 🚀 Mejoras exclusivas de ArgusX

> Las funciones siguientes son añadidos sobre Argus. Todas las capturas usan el tema OLED negro puro integrado (interfaz en inglés).

<table>
<tr>
<td width="50%" valign="top"><img src="docs/images/features/governor-en.png" width="390" alt="Página del planificador: coordinación con XLST-ACE, perfiles, reglas por proceso y registro de gobernanza"><br><b>Planificador y modo juego</b>: Cuatro ranuras de perfil y reglas por proceso con prioridad, afinidad, CPU Sets, modo eficiencia, prioridad de E/S y memoria, límites estrictos de CPU/memoria por Job Object, disparadores condicionales retardados, aislamiento de núcleos y máscaras de afinidad; ProBalance de tres niveles, reversión sin pérdidas del modo juego, modo simulación y registro de gobernanza; detecta XLST-ACE y le cede el control o se enlaza con un clic para evitar conflictos.</td>
<td width="50%" valign="top"><img src="docs/images/features/dpc-en.gif" width="390" alt="Página de latencia DPC: ISR, DPC, Timer DPC, Threaded DPC y latencia de activación del planificador en vivo"><br><b>Latencia DPC / ISR</b>: Precalienta el seguimiento ETW mientras la página está visible y muestra en vivo latencias de ISR, DPC, Timer DPC, Threaded DPC y activación del planificador; atribuye eventos a controladores y rutinas con umbrales de aviso/crítico, estadísticas, historial y accesos a DPC/Timer Fix, y deja de recopilar al salir.</td>
</tr>
<tr>
<td width="50%" valign="top"><img src="docs/images/features/vram-en.gif" width="390" alt="Página de VRAM: desglose, gráfico de tendencia y tendencias y picos por proceso"><br><b>Diagnóstico de VRAM</b>: Se adapta a GPU dedicadas y presupuestos compartidos de GPU integradas, con desglose de VRAM, tendencia en la página y marca de pico, tendencia y pico por proceso (plegados por defecto), liberación segura de VRAM, avisos de presión y vínculo con procesos destacados.</td>
<td width="50%" valign="top"><img src="docs/images/features/memory-en.gif" width="390" alt="Página de limpieza de memoria: composición, preajustes, objetivos y guardia de memoria"><br><b>Limpieza y guardia de memoria</b>: Resumen de memoria física y caché recuperable; preajustes suave, profundo, solo conjunto de trabajo y personalizado; objetivos de limpieza por elemento con etiquetas de riesgo; la guardia de memoria recorta conjuntos de trabajo en segundo plano bajo presión sostenida, con limpieza automática por nivel/temporizador, atajo de liberación y cesión a XLST-ACE.</td>
</tr>
<tr>
<td width="50%" valign="top"><img src="docs/images/features/memory-timing-en.png" width="390" alt="Página de tiempos de memoria: frecuencias, timings, PMIC y módulos"><br><b>Tiempos de memoria</b>: Lee SPD/PMIC DDR5 y datos UMC de AMD para mostrar frecuencia de memoria, FCLK/UCLK, tiempos primarios y secundarios, refresco y terciarios, voltaje/corriente/potencia del PMIC, detalles de DRAM y módulo, y estado de temperatura, con actualización y vista de datos sin procesar.</td>
<td width="50%" valign="top"><img src="docs/images/features/processes-en.gif" width="390" alt="Página de procesos: cambio entre aplicaciones, árbol de procesos y lista, y búsqueda"><br><b>Gestión de procesos e inspector 4 en 1</b>: Vistas de aplicaciones, árbol de procesos y lista; ordenación por nombre Windows/pinyin, descripciones de subprocesos de navegador, selección múltiple y acciones en lote, confirmación antes de finalizar, Esc para minimizar, hasta 100 procesos destacados y mapa de árbol de procesos; el inspector 4 en 1 cubre hilos, módulos DLL, mapa de memoria virtual y cadenas de espera (detección de bloqueos/ventanas colgadas), además de recorte de conjunto de trabajo y bloqueo de programas IFEO sin sobrecarga.</td>
</tr>
</table>

### 🧩 Más funciones exclusivas y mejoradas

<table>
<tr>
<td width="50%" valign="top"><b>Gestor de inicio en tres secciones</b><br>Aplicaciones de inicio, servicios y tareas programadas en un solo lugar, cubriendo registro de 32/64 bits, carpetas de inicio, paquetes de aplicaciones, servicios de autoinicio (recordando el tipo de inicio original entre reinicios) y tareas programadas con columna de desencadenadores, además de detección de archivos faltantes y reparación con un clic.</td>
<td width="50%" valign="top"><b>Servicios, conexiones y dispositivos USB</b><br>Salto por inicial pinyin en Servicios; buscar y desconectar conexiones por puerto; velocidad de enlace USB y salud de NVMe puenteado por USB en Discos.</td>
</tr>
<tr>
<td width="50%" valign="top"><b>Reemplazar el Administrador de tareas</b><br>Reemplaza el Administrador de tareas del sistema y responde a Ctrl+Shift+Esc, con detección de archivos faltantes en directorios protegidos y reparación con un clic.</td>
<td width="50%" valign="top"><b>Bandeja nativa ligera y apariencia</b><br>Icono nativo Win32 en la bandeja con uso de CPU en vivo y menú contextual, opción de ocultarlo; temas claro, oscuro, OLED negro puro, materiales Mica y 9 idiomas de interfaz.</td>
</tr>
<tr>
<td width="50%" valign="top"><b>Actualizaciones configurables y privilegios a demanda</b><br>Configura tu propio repositorio y clave pública Minisign en `resources/app.json` (totalmente sin conexión si está vacío); el servicio privilegiado opcional permite acciones del sistema sin elevar la interfaz principal.</td>
<td width="50%" valign="top"><b>Detalles refinados</b><br>Reglas y cambios de prioridad con clic derecho, selección múltiple y acciones en lote, descripciones de subprocesos de navegador, confirmación antes de finalizar, Esc para minimizar, búsqueda por inicial pinyin en servicios, hasta 100 procesos destacados, mapa de árbol de procesos, ordenación Windows/pinyin, icono de bandeja oculto, columna de desencadenadores de tareas programadas y más.</td>
</tr>
</table>

### 🪟 Capacidades básicas

Procesos, Rendimiento, Historial, Bloqueos de archivos, Conexiones, Servicios, Inicio, Configuración y Acerca de cubren lo esencial, con búsqueda, ordenación, selección múltiple, acciones en lote, cierre de árboles de procesos, temas claro/oscuro/OLED negro puro y 9 idiomas de interfaz.

## 📦 Descarga

[GitHub Releases](https://github.com/XLST-Qemu/ArgusX/releases).

| Archivo | Descripción |
| --- | --- |
| `ArgusX_<version>_x64-setup.exe` / `ArgusX_<version>_arm64-setup.exe` | **Instalador, recomendado.** Instala para todos los usuarios en `Program Files`. La instalación y las actualizaciones requieren autorización de administrador. Admite actualizaciones integradas. |
| `ArgusX_<version>_x64.exe` / `ArgusX_<version>_arm64.exe` | **Versión portátil.** Ejecutable independiente que comparte la configuración y el historial con la versión instalada. No admite actualizaciones automáticas. |
| `SHA256SUMS.txt` | Sumas SHA-256 de los archivos de la versión. |

[Política de firma de código](#code-signing-policy) · [Política de privacidad (inglés)](PRIVACY.md#english)

<a id="system-requirements"></a>

## 💻 Requisitos del sistema

- **Sistema operativo**: Windows 10 22H2 —compilación 19045— o posterior, incluido Windows 11; arquitecturas x64 y ARM64.
- **Gráficos**: dispositivo gráfico y controlador compatibles con DirectX 11.

Las versiones de Windows verificadas, las diferencias entre funciones y los permisos necesarios se detallan en la [guía de compatibilidad](docs/guide/hardware-data.md#系统兼容范围), en chino.

<a id="build-from-source"></a>

## 🔧 Compilar desde el código fuente

Requisitos:

- Cadena de herramientas Rust `stable-x86_64-pc-windows-msvc` o `stable-aarch64-pc-windows-msvc`, versión 1.100.0 o posterior.
- Node.js 26.x desde 26.13.1, o 24.x LTS desde 24.22.3, y pnpm 12.18.0.
- Visual Studio Build Tools con la carga de trabajo de desarrollo de escritorio con C++.

Ejecutar en PowerShell desde la raíz del repositorio:

```powershell
.\start.bat           # Desarrollo: recompila y reinicia al cambiar Rust o recursos; si falla, conserva la instancia actual
.\start.bat build     # Compilación de distribución: genera target\release\argusx.exe
```

La [guía de desarrollo](docs/development/README.md), en chino, explica las comprobaciones de código, la creación del instalador y la limpieza de cachés.

<a id="keyboard-shortcuts"></a>

## 🔑 Atajos de teclado

| Acción | Teclas |
| --- | --- |
| Cambiar de página | <kbd>Ctrl</kbd>+<kbd>1</kbd> … <kbd>Ctrl</kbd>+<kbd>8</kbd> |
| Página siguiente / anterior | <kbd>Ctrl</kbd>+<kbd>Tab</kbd> / <kbd>Ctrl</kbd>+<kbd>Shift</kbd>+<kbd>Tab</kbd> |
| Buscar procesos | <kbd>Ctrl</kbd>+<kbd>F</kbd> |
| Pausar temporalmente las actualizaciones | Mantener <kbd>Ctrl</kbd>; soltar para reanudar, en Procesos y Rendimiento |
| Abrir detalles | <kbd>Enter</kbd> |
| Finalizar tarea | <kbd>Alt</kbd>+<kbd>E</kbd> o <kbd>Delete</kbd>; <kbd>Shift</kbd>+<kbd>Delete</kbd> omite la confirmación |
| Mostrar u ocultar la ventana, global | <kbd>Ctrl</kbd>+<kbd>Alt</kbd>+<kbd>Esc</kbd> |

La lista completa está en **Configuración → Atajos de teclado → Ver atajos**. La [guía de uso](docs/guide/README.md), en chino, incluye más detalles.

<a id="documentation"></a>

## 📚 Documentación

| Documento | Contenido |
| --- | --- |
| [Primeros pasos](docs/start/quick-start.md) | Inicio rápido, presentación de ArgusX, instalación y actualizaciones, comparación con el Administrador de tareas de Windows |
| [Guía de uso](docs/guide/README.md) | Interfaz y operaciones, bandeja y atajos, configuración, fuentes y límites de los datos de hardware |
| [Guía de desarrollo](docs/development/README.md) | Entorno y comandos, compilación y cachés, referencias y medición del rendimiento |
| [Arquitectura](docs/architecture/README.md) | Capas del sistema, flujo de datos, tecnologías y responsabilidades de los módulos |
| [Diseño](docs/design/README.md) | Principios de diseño, animación de gráficos, aspecto y materiales de las ventanas |
| [Problemas conocidos](docs/known-issues.md) | Limitaciones de la versión actual |
| [Registro de cambios](changelog/es-ES.md) | Cambios detallados de cada versión |

## 🤝 Contribuir

Se agradecen los informes de problemas y las solicitudes de cambios. Antes de contribuir, consulte la [guía de contribución](.github/CONTRIBUTING.md), en chino. Las vulnerabilidades deben comunicarse de forma privada según la [política de seguridad](.github/SECURITY.md), también en chino.

<a id="roadmap"></a>

## 🧭 Hoja de ruta

La [hoja de ruta](docs/roadmap.md), en chino, recoge los hitos completados y el plan completo. Entre los trabajos actuales y previstos:

- [ ] **Más sensores de hardware**: ampliar la cobertura de hardware de consumo mediante el controlador oficial PawnIO; consultar el [hardware compatible](docs/guide/hardware-data.md), en chino.
- [ ] **Más combinaciones de teclas**: distinguir modificadores izquierdos y derechos, y admitir combinaciones compuestas solo por modificadores o por dos teclas normales.

## 🙏 Agradecimientos

ArgusX se basa en los siguientes proyectos de código abierto:

| Proyecto | Uso |
| --- | --- |
| [Argus](https://github.com/Ray-lea/Argus) | Upstream Windows Task Manager (`AGPL-3.0-or-later`, © 2026 Argus contributors) |
| [GPUI Kit](https://gpui-kit.com/) | Componentes nativos de escritorio, ventanas, tablas y gráficos |
| [windows-rs](https://github.com/microsoft/windows-rs) | Enlaces de Rust para las API nativas de Windows |
| [Biome](https://biomejs.dev/), [NSIS](https://nsis.sourceforge.io/) | Comprobaciones de desarrollo y empaquetado para Windows |
| [serde](https://serde.rs/), [reqwest](https://github.com/seanmonstar/reqwest) y otros crates de Rust | Serialización, solicitudes de red y funciones básicas |
| [PawnIO](https://pawnio.eu/), [PawnIO.Modules](https://github.com/namazso/PawnIO.Modules) | Controlador firmado y módulos de recopilación para los sensores opcionales del kernel |
| [ZenStates-Core](https://github.com/irusanov/ZenStates-Core), [LibreHardwareMonitor](https://github.com/LibreHardwareMonitor/LibreHardwareMonitor), [GNR-SMU](https://github.com/Kyworn/gnr-smu) | Referencias de la disposición de registros de CPU, como las tablas AMD SMU |
| [Intel IGCL](https://github.com/intel/drivers.gpu.control-library), [AMD ADL](https://github.com/GPUOpen-LibrariesAndSDKs/display-library) | Interfaces de telemetría de GPU |

La lista completa de componentes de terceros y sus avisos de licencia se encuentra en [THIRD-PARTY-NOTICES.txt](THIRD-PARTY-NOTICES.txt).

<a id="license"></a>

## 📄 Licencia

ArgusX es software libre distribuido bajo la [Licencia Pública General Affero de GNU](LICENSE), versión 3 o, a elección del usuario, cualquier versión posterior (`AGPL-3.0-or-later`).

<div align="center">
<br>
<sub>ArgusX · Administrador de tareas para Windows · © 2026 Argus contributors</sub>
</div>
