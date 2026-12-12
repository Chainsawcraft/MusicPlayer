# MusicPlayer

Primer esqueleto de un reproductor musical de escritorio para Linux, escrito en Rust con Iced.

## Estado de esta entrega

Incluye:

- Ventana inicial con Iced 0.14.
- Lectura y creación de `~/.config/MusicPlayer/config.toml`.
- Colores configurables mediante valores hexadecimales.
- Solicitud de ventana transparente y blur mediante las opciones de ventana de Iced.
- Estructura inicial de interfaz minimalista.
- Configuración de directorio musical y carpeta personalizada de portadas (el escáner de portadas aún no está implementado).

Todavía no incluye reproducción de audio, exploración de biblioteca, caché de portadas, recarga en caliente ni integración MPRIS.

## Requisitos

- Rust y Cargo (edición 2024).
- Dependencias de sistema requeridas por Iced/wgpu y el backend gráfico disponible en tu instalación Linux.

## Ejecutar

```bash
cargo check
cargo run
```

La primera compilación descargará las dependencias de crates.io.

## Configuración

Al iniciar, MusicPlayer crea `~/.config/MusicPlayer/config.toml` si no existe.

Los colores se configuran en `[appearance.colors]`. Los valores aceptados son `#RRGGBB` y `#RRGGBBAA`.

- `background_opacity`: alfa del fondo de la aplicación.
- `panel_opacity`: alfa de los paneles dibujados por la interfaz.
- `transparent`: solicita una ventana transparente al backend de ventana.
- `blur_enabled`: solicita blur de ventana cuando la transparencia está habilitada.

El blur real depende del soporte del backend Wayland y del compositor. En Hyprland puede ser necesario activar el blur global y crear una regla para la clase real de la ventana. No se presupone aquí un `class` sin comprobarlo: consulta `hyprctl clients` con la aplicación abierta.

## Importante sobre validación

Este entorno de generación no tiene `rustc` ni `cargo`, así que no se pudo ejecutar `cargo check` aquí. La versión de Iced y las opciones `window::Settings::{transparent, blur}` se contrastaron con la documentación de Iced 0.14. Ejecuta `cargo check` en tu Arch Linux antes de continuar y comparte cualquier error completo para corregirlo.
