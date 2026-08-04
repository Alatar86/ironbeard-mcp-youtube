

# ironbeard-mcp-youtube

Servidor MCP para extraer transcripciones de videos de YouTube. Binario único de Rust. No se necesita Python, Node ni yt-dlp.

## Características

- Extrae transcripciones de cualquier video de YouTube que tenga subtítulos
- Cuatro formatos de salida: texto plano, con marcas de tiempo, subtítulos SRT, JSON
- Resolución de idioma con coincidencia de prefijo y recuperación automática
- Caché basado en archivos con TTL de 7 días (claves hash SHA-256)
- Reintentos con retroceso exponencial ante errores de red
- Guarda las transcripciones en formato Markdown con frontmatter YAML
- Funciona en Linux, macOS y Windows
- Se integra con Claude Desktop, Cursor o cualquier cliente MCP

## Instalación

```bash
git clone https://github.com/Alatar86/ironbeard-mcp-youtube.git
cd ironbeard-mcp-youtube
cargo build --release
```

El binario se encuentra en `target/release/ironbeard-mcp-youtube`.

## Uso

### Configuración del servidor MCP

El servidor se ejecuta sobre stdio. Apunta tu cliente MCP al binario.

**Claude Desktop** (`~/Library/Application Support/Claude/claude_desktop_config.json` en macOS):

```json
{
  "mcpServers": {
    "youtube-transcript": {
      "command": "/path/to/ironbeard-mcp-youtube"
    }
  }
}
```

**Cursor** (`.cursor/mcp.json` en la raíz del espacio de trabajo):

```json
{
  "mcpServers": {
    "youtube-transcript": {
      "command": "/path/to/ironbeard-mcp-youtube"
    }
  }
}
```

### Herramienta: `get_youtube_transcript`

| Parámetro  | Tipo     | Requerido | Descripción |
|------------|----------|----------|-------------|
| `url`      | `string` | Sí      | URL del video de YouTube o ID de video de 11 caracteres |
| `language` | `string` | No       | Código de idioma BCP-47 (por ejemplo, `en`, `es`, `ja`). Por defecto, usa el idioma principal del video. |
| `format`   | `string` | No       | Formato de salida: `plain` (por defecto), `timestamped`, `srt`, `json` |

**Formatos de URL aceptados:**
- `https://www.youtube.com/watch?v=VIDEO_ID`
- `https://youtu.be/VIDEO_ID`
- `https://youtube.com/embed/VIDEO_ID`
- ID de video de 11 caracteres en texto plano (por ejemplo, `dQw4w9WgXcQ`)

### Opciones de línea de comandos

| Bandera | Descripción | Predeterminado |
|------|-------------|---------|
| `--transcript-dir <PATH>` | Dónde guardar los archivos `.md` de transcripción | `~/Documents/youtube-transcripts` |
| `--cache-dir <PATH>` | Dónde almacenar el JSON en caché de las transcripciones | Directorio de caché de la plataforma (ver más abajo) |

### Como biblioteca de Rust

```rust
use ironbeard_mcp_youtube::{TranscriptService, OutputFormat, SaveOutcome};

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let service = TranscriptService::new()?;

    let result = service
        .get_transcript("dQw4w9WgXcQ", Some("en"), OutputFormat::Plain)
        .await?;

    println!("{}", result.formatted_text);
    match &result.save_outcome {
        SaveOutcome::Saved(path) => println!("Saved to: {}", path.display()),
        SaveOutcome::Failed(err) => eprintln!("Save failed: {}", err),
        SaveOutcome::NotAttempted => {}
    }
    Ok(())
}
```

## Formatos de salida

### Texto plano

Todo el texto de los subtítulos unido con espacios:

```
We're no strangers to love You know the rules and so do I...
```

### Con marcas de tiempo

Cada segmento con el prefijo `[HH:MM:SS]`:

```
[00:00:18] We're no strangers to love
[00:00:22] You know the rules and so do I
```

### SRT

Formato estándar de subtítulos SubRip:

```
1
00:00:18,000 --> 00:00:22,000
We're no strangers to love

2
00:00:22,000 --> 00:00:27,000
You know the rules and so do I
```

### JSON

Arreglo estructurado:

```json
[
  {"start": 18.0, "duration": 4.0, "text": "We're no strangers to love"},
  {"start": 22.0, "duration": 5.0, "text": "You know the rules and so do I"}
]
```

## Transcripciones guardadas

Cada transcripción se guarda como un archivo Markdown llamado `{title} - {author}.md` con frontmatter YAML:

```markdown
---
title: "Never Gonna Give You Up"
author: "Rick Astley"
video_id: "dQw4w9WgXcQ"
url: "https://www.youtube.com/watch?v=dQw4w9WgXcQ"
language: "en"
duration: "00:03:33"
duration_seconds: 213
date_saved: "2026-02-17"
---

# Never Gonna Give You Up

We're no strangers to love You know the rules and so do I...
```

## Configuración

| Variable de entorno | Descripción | Predeterminado |
|---------------------|-------------|---------|
| `TRANSCRIPT_DIR`    | Dónde se guardan los archivos de transcripción `.md` | `~/Documents/youtube-transcripts` |
| `YT_CLIENT_VERSION` | Versión de la app de YouTube para Android que se envía a la API de innertube. Anula cuando YouTube descontinúa la versión integrada (ver [Solución de problemas](#troubleshooting)) | `21.02.35` |

Puedes establecer esto en la configuración de tu cliente MCP:

```json
{
  "mcpServers": {
    "youtube-transcript": {
      "command": "/path/to/ironbeard-mcp-youtube",
      "env": {
        "TRANSCRIPT_DIR": "/path/to/my/transcripts"
      }
    }
  }
}
```

La bandera `--transcript-dir` de la CLI tiene prioridad sobre la variable de entorno.

## Caché

Las transcripciones se almacenan en caché como archivos JSON en el directorio de caché de la plataforma:

| Plataforma | Directorio |
|----------|-----------|
| Linux    | `~/.cache/ironbeard-mcp-youtube/` |
| macOS    | `~/Library/Caches/ironbeard-mcp-youtube/` |
| Windows  | `%LOCALAPPDATA%\ironbeard-mcp-youtube\` |

Las claves de caché son hashes SHA-256 de `video_id + language`. Las entradas expiran después de 7 días y se limpian al acceder a ellas.

## Cómo funciona

1. Analizar el ID del video desde la URL o el ID en texto plano
2. Verificar la caché de archivos en busca de una entrada válida
3. En caso de no encontrarla, consultar la API `/player` de innertube de YouTube para obtener metadatos y URLs de pistas de subtítulos
4. Obtener el XML timedtext desde la pista de subtítulos resuelta
5. Analizar el XML en líneas de transcripción y decodificar entidades HTML
6. Almacenar en caché el resultado en formato JSON
7. Guardar la transcripción en formato Markdown con frontmatter YAML
8. Formatear y devolver la transcripción en el formato de salida solicitado

La resolución del idioma intenta primero una coincidencia exacta, luego una coincidencia de prefijo (`en` coincide con `en-US`) y, finalmente, vuelve a la primera pista disponible. Las solicitudes de red se reintentan hasta 3 veces con retroceso exponencial (1s, 2s, 4s).

## Arquitectura

```
src/
  main.rs           - Entry point, CLI args, starts MCP server on stdio
  lib.rs            - Public API exports
  server.rs         - MCP server (rmcp 0.15), tool definitions
  service.rs        - TranscriptService: fetch, cache, format, save
  config.rs         - Configuration (directories, env vars, defaults)
  youtube/
    mod.rs          - Video ID parsing, module exports
    api.rs          - Transcript fetching with retry logic
    client.rs       - HTTP client with cookie/consent handling
    parser.rs       - Player API JSON, timedtext XML, and json3 parsing
    proto.rs        - Manual protobuf encoding for innertube params
    types.rs        - Data structures (TranscriptLine, VideoMetadata, etc.)
    error.rs        - Error types (VideoNotFound, NoCaptions, RateLimited, etc.)
  processing/
    mod.rs          - Output formatters (plain, timestamped, SRT, JSON)
  cache/
    mod.rs          - File-based transcript cache with SHA-256 keys and TTL
tests/
  integration_test.rs - End-to-end tests against live YouTube
```

## Dependencias

| Crate | Propósito |
|-------|---------|
| `rmcp` | Framework de servidor MCP (transporte stdio) |
| `tokio` | Runtime asíncrono |
| `reqwest` | Cliente HTTP con soporte para cookies |
| `serde` / `serde_json` | Serialización |
| `schemars` | Generación de esquemas JSON Schema para la entrada de la herramienta MCP |
| `regex` | Análisis de URLs, extracción de XML |
| `sha2` | Hash de claves de caché |
| `dirs` | Resolución de directorios según la plataforma |
| `clap` | Análisis de argumentos de la CLI |
| `chrono` | Formato de fechas para el frontmatter |
| `anyhow` | Manejo de errores de la aplicación |
| `thiserror` | Derivación de tipos de error |
| `tracing` / `tracing-subscriber` | Registros estructurados |
| `base64` / `urlencoding` | Codificación de parámetros Protobuf para la API de innertube |
| `slug` | Slugificación de nombres de archivo para títulos no latinos |
| `lazy_static` | Compilación estática de expresiones regulares |

## Desarrollo

```bash
# Pruebas unitarias (sin conexión)
cargo test --lib

# Todas las pruebas, incluidas las de integración (se conecta a YouTube)
cargo test

# Verificar formato
cargo fmt --check

# Linter
cargo clippy

# Compilar versión de lanzamiento
cargo build --release
```

## Solución de problemas

### Cada extracción falla con "Player API returned HTTP 400"

YouTube descontinúa periódicamente versiones antiguas de la aplicación para Android, y las solicitudes que impersonan una versión descontinuada se rechazan con HTTP 400 ("Precondition check failed"). Si todos los videos comienzan a fallar de esta manera, es probable que la versión del cliente integrada haya sido descontinuada.

Corrígelo sin volver a compilar estableciendo `YT_CLIENT_VERSION` en una versión actual de la app de Android — yt-dlp rastrea una en [`INNERTUBE_CLIENTS['android']`](https://github.com/yt-dlp/yt-dlp/blob/master/yt_dlp/extractor/youtube/_base.py):

```json
{
  "mcpServers": {
    "youtube-transcript": {
      "command": "/path/to/ironbeard-mcp-youtube",
      "env": {
        "YT_CLIENT_VERSION": "21.02.35"
      }
    }
  }
}
```

## Limitaciones

- El video requiere subtítulos (generados por humanos o automáticamente)
- El video debe ser público
- La disponibilidad de idiomas depende de lo que tenga YouTube
- Las solicitudes rápidas pueden ser limitadas por tasa (el servidor reintenta automáticamente)

## Licencia

MIT

## Contacto

Reportes de errores: [GitHub Issues](https://github.com/Alatar86/ironbeard-mcp-youtube/issues) o Ironbeardai@gmail.com
