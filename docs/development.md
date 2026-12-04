# Разработка

## Окружение (Windows)

1. **Rust:** rustup, toolchain `stable-x86_64-pc-windows-msvc` (проверено на 1.100). Для
   проверок нужен компонент clippy: `rustup component add clippy`.
2. **Visual Studio Build Tools 2022** с набором C++: компоновщик MSVC (`link.exe`) и
   Windows SDK. Минимальная установка:
   ```
   winget install --id Microsoft.VisualStudio.2022.BuildTools -e --override "--quiet --wait --norestart --add Microsoft.VisualStudio.Component.VC.Tools.x86.x64 --add Microsoft.VisualStudio.Component.Windows11SDK.26100"
   ```
   Внимание: если в PATH раньше окажется `link.exe` из Git (`C:\Program Files\Git\usr\bin`),
   cargo всё равно найдёт правильный компоновщик через реестр Visual Studio.
3. **Место на диске:** `target/` занимает около 1,5 ГБ для release-сборки. Для зависимостей
   отладочная информация отключена (`[profile.dev.package."*"] debug = false`).

## Сборка и запуск

```
cargo build --release      # ~2–5 мин с нуля, дальше ~1–2 мин
cargo run --release
cargo test --release       # тесты (используют те же артефакты, что и release)
cargo clippy --release --all-targets
```

Удобно собирать только release: тесты и clippy тогда переиспользуют уже собранные
зависимости.

Профили (`Cargo.toml`):
- `dev`: зависимости с `opt-level = 2`, иначе wgpu, naga и egui работают слишком медленно.
  Для своего кода в dev-сборке остаются только номера строк.
- `release`: `lto = "thin"`.

## Тесты

26 тестов: 24 запускаются автоматически, 2 — вручную:

| Область | Что проверяется |
|---|---|
| `geo` | перевод координат туда и обратно, Mercator, расстояние, интерполяция и курс по большому кругу |
| `projection` | центр в начале координат; сфера и карта совпадают возле центра; север вверху, восток справа |
| `data::land` | разбор GeoJSON, суша и океан в нужных точках, дробное покрытие пикселя |
| `layers::ships::sea_routes` | связность сети; Суэц и Панама используются; **ни одно открытое ребро не пересекает сушу** |
| `layers::ships` | движение по маршруту, разворот в порту |
| `layers::wind` | билинейная выборка и перенос через 180°, направление ветра, пояса циркуляции, частицы |
| `data::gfs`, `data::currents`, `data::climate`, `data::grid`, `sim` | выбор прогона, разбор CSV и DODS, усреднение (включая угловое), даты |

Тесты на реальных файлах NOAA запускаются вручную с переменными окружения:
```
GFS_SAMPLE=путь\к\gfs.grb2 WAVE_SAMPLE=путь\к\wave.grb2 cargo test --release -- --include-ignored
```
Скачанные файлы лежат в кэше `%LOCALAPPDATA%\earth-viz\cache`.

## Инструменты для проверки картинки

- `--bench N` — отрисовать N кадров, вывести средний FPS (первые 10 кадров не считаются)
  и выйти.
- `--screenshot файл.bmp` — сохранить последний кадр. Работает на DX12 и Vulkan; на OpenGL
  поверхность нельзя прочитать, и ключ игнорируется.
- `--view ШИРОТА,ДОЛГОТА,КМ`, `--select ID --follow`, `--climate ГОД`, `--waves`, `--currents`,
  `--no-wind`, `--offline` — воспроизводимая сцена для скриншота.

Пример: проверить переход в карту у Гибралтара на OpenGL:
```
.\target\release\earth-viz.exe --gl --view 36,-5.5,150 --bench 300
```

## Известные проблемы и решения

| Проблема | Причина | Что сделано |
|---|---|---|
| Вылет на Vulkan с Intel UHD | падение в драйвере при создании устройства | порядок по умолчанию DX12 → GL, Vulkan только через `WGPU_BACKEND=vulkan` |
| data.giss.nasa.gov недоступен | обрыв TLS-соединения (вероятно, блокировка) | зеркало NOAA PSL через OPeNDAP |
| Медленный ERDDAP | особенность сервера | параллельные запросы u и v, кэш 12 ч |
| Совместный запрос u и v в ERDDAP даёт 503 | ограничение сервера | два отдельных запроса |
| GFS-Wave в JPEG2000 | формат NOAA | декодер `hayro` (чистый Rust) |
| В шрифте egui нет «▲ → ◀ ▶» | ограниченный набор глифов | обычные символы ASCII |
| `shared` — зарезервированное слово в WGSL | спецификация WGSL | переименовано |

## API зависимостей (заметки)

API wgpu часто меняется между версиями. Сверяйтесь с исходниками в
`~/.cargo/registry/src/*/wgpu-30.*`, а не с памятью. Что поменялось к wgpu 30:
- `InstanceDescriptor` содержит `display` (передаётся `OwnedDisplayHandle` из winit);
- `get_current_texture()` возвращает перечисление `CurrentSurfaceTexture`;
- кадр показывается через `queue.present(frame)`;
- `bind_group_layouts: &[Option<&BindGroupLayout>]`, `immediate_size`, `multiview_mask`;
- у `DepthStencilState` поля `depth_write_enabled` и `depth_compare` стали `Option`;
- у `SurfaceConfiguration` есть `color_space`, у `RequestAdapterOptions` —
  `apply_limit_buckets`.

В glam 0.34 функции камеры вынесены в модули: `glam::camera::rh::view::look_at_mat4` и
`glam::camera::rh::proj::directx::perspective` (WebGPU: Z от 0 до 1, Y вверх).

## Правила проекта (из TASK.md)

- Код и комментарии на английском, общение с владельцем на русском.
- Только бесплатные данные. Любые скачивания, регистрации и ключи сначала согласуются с
  владельцем.
- Не добавлять тяжёлые зависимости без причины. Например, вместо `reqwest` с tokio
  используется `ureq`.
- Каждое изменение проверяется реальной сборкой, `cargo clippy`, тестами и запуском.

## Этап 7 (браузер) — что подготовлено и что предстоит

Подготовлено:
- `lib.rs::run()` отделён от `main.rs`;
- сеть и потоки закрыты `cfg(not(target_arch = "wasm32"))`;
- ограничения WebGL2, без compute-шейдеров;
- декодер JPEG2000 на чистом Rust.

Предстоит:
- точка входа `wasm-bindgen`, асинхронная инициализация wgpu вместо `pollster`;
- сборка через `trunk` или `wasm-bindgen-cli`;
- загрузка данных через `fetch` браузера. Нужно проверить CORS у NOMADS, ERDDAP и PSL;
  возможно, понадобится прокси или предварительно подготовленные файлы;
- оптимизация размера wasm (`opt-level = "z"`, `lto`, `wasm-opt`).
