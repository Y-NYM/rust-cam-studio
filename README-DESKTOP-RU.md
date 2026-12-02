# Rust Cam Studio для Windows и macOS

- [Windows x64 0.6.2](https://github.com/Y-NYM/rust-cam-studio/releases/tag/v0.6.2)
- [macOS Universal 0.6.0](https://github.com/Y-NYM/rust-cam-studio/releases/tag/v0.6.0)

## Камера в Windows 0.6.2

Откройте `RustCamStudio.exe` и включите камеру. Пробел, Enter и кнопка
«Сделать снимок» сохраняют JPEG с текущим эффектом. Сразу после снимка
можно продолжить съёмку. Папка по умолчанию — «Загрузки / Rust Cam».
В настройках доступны выбор папки и её открытие в Проводнике.

Windows использует Media Foundation с автоматическим подбором режима камеры.
Живой предпросмотр обрабатывается в фоне. Запись видео доступна в Android.

## Сборка из исходников

Распакуйте [архив исходников с ресурсами](https://github.com/Y-NYM/rust-cam-studio/releases/download/v0.6.2/RustCam-Studio-source.zip).

- Windows: `powershell -ExecutionPolicy Bypass -File .\build-windows.ps1`
- macOS: `bash build-macos.sh` с Rust и Xcode Command Line Tools
- Тесты: `cargo test -p dazz-core -p dazzcam --lib --locked`

Командный экспорт: `RustCamStudio.exe --render input.jpg --output result.png --camera instsqc`.

## Проверка

На Windows 11 проверены запуск и повторное включение HP Wide Vision HD Camera,
съёмка по обеим клавишам и экспорт JPEG/PNG. Windows 10 ещё требует проверки.
Архив macOS 0.6.0 имеет ad-hoc подпись. Запуск приложения на физическом Mac
ещё не проверялся.
