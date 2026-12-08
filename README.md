<h1><img src="docs/muzer.png" width="44" height="44" align="top" alt=""> Muzer</h1>

[![Windows x64](https://img.shields.io/badge/Windows-x64-2675BF)](https://github.com/USBashka/Muzer/releases/latest)
[![Rust](https://img.shields.io/badge/Rust-2021-A94724?logo=rust&logoColor=white)](https://www.rust-lang.org/)
[![Rusterize](https://img.shields.io/badge/UI-Rusterize-486546)](https://github.com/USBashka/Rusterize)
[![Discogs-EffNet](https://img.shields.io/badge/Аудиомодель-Discogs--EffNet-74508C)](https://essentia.upf.edu/models/feature-extractors/discogs-effnet/)
[![ONNX Runtime](https://img.shields.io/badge/ONNX_Runtime-1.22-385B77?logo=onnx&logoColor=white)](https://onnxruntime.ai/)
[![SQLite](https://img.shields.io/badge/SQLite-295A72?logo=sqlite&logoColor=white)](https://sqlite.org/)

Muzer — музыкальный плеер для локальной коллекции. Перетащите в окно папку с музыкой и включите любой трек. Плеер проанализирует звучание на вашем компьютере и предложит песни из коллекции с учётом ваших лайков и прослушиваний.

**[Скачать для Windows x64](https://github.com/USBashka/Muzer/releases/latest/download/Muzer-Windows-x64.zip)** · [Все выпуски](https://github.com/USBashka/Muzer/releases)

![Окно Muzer во время воспроизведения Nevermind группы Onlap. Слева — обложка и визуализатор, справа — рекомендации из медиатеки.](docs/player.png)

## Начало работы

1. Распакуйте ZIP целиком и запустите `Muzer.exe`.
2. Перетащите одну или несколько папок в окно либо нажмите «Добавить папку». Плеер найдёт музыку и во вложенных папках. Слушать можно уже во время индексации.
3. Отмечайте любимые треки сердечком. Они попадут во вкладку «Лайки», а похожие по звучанию песни поднимутся в рекомендациях. Кнопка «Скрыть» исключит трек из следующих рекомендаций.

## Медиатека

- **Рекомендации по звучанию.** Discogs-EffNet вычисляет эмбеддинг каждого трека и определяет его музыкальный стиль. Похожие на лайки записи получают больше баллов. Недавние прослушивания, повторы и сходство со скрытыми песнями снижают оценку. Muzer выбирает следующий трек случайно. Чем больше баллов у песни, тем выше её шанс прозвучать.
- **Обложки и теги.** Приоритет у обложки, встроенной в аудиофайл. Для остальных записей Muzer ищет изображение в интернете и использует локальную обложку из папки. Плеер исправляет распространённые ошибки кодировки тегов и находит дубликаты по содержимому и акустическому отпечатку.
- **Песни и исполнители.** Кнопка «i» открывает сведения о записи и текст песни. Нажмите имя исполнителя, чтобы увидеть биографию и все его треки из ваших папок. Их можно слушать подряд, в том числе без интернета.
- **Плейлист и файлы.** Лайки сохраняются в `Лайки.m3u8`. Название трека можно перетащить в другое приложение как файл. Во время воспроизведения визуализатор показывает 40 частотных полос.

[Подробнее об индексации, баллах и хранении данных](docs/library.md)

## Управление

| Действие | Клавиша или кнопка |
| --- | --- |
| Воспроизведение и пауза | `Пробел` |
| Следующий трек | `→` |
| К началу трека, в первые три секунды — к предыдущему | `←` |
| Изменить громкость на пять процентных пунктов | `↑` / `↓` |
| Выключить звук или вернуть прежнюю громкость | `M` или щелчок по динамику |
| Назад и вперёд по открытым страницам | Боковые кнопки мыши |
| Найти трек в библиотеке | `Ctrl+F` |
| Добавить папку | `Ctrl+O` |

## Сборка

Для сборки под Windows x64 нужны Rust с целью `x86_64-pc-windows-msvc`, Visual Studio Build Tools с компонентами C++ и Windows SDK. Rusterize подключён как подмодуль Git.

```powershell
git clone --recurse-submodules https://github.com/USBashka/Muzer.git
cd Muzer
cargo build --locked --release
```

Скопируйте DLL из [готового комплекта для Windows](https://github.com/USBashka/Muzer/releases/latest/download/Muzer-Windows-x64.zip) в `target/release` рядом с `muzer.exe`. Для запуска всех тестов скопируйте DLL также в `target/release/deps` и выполните `cargo test --locked --release -- --include-ignored --test-threads=1`. Часть проверок открывает окно и звуковое устройство Windows или обращается к музыкальным каталогам.

Модель Discogs-EffNet разработала Music Technology Group Университета Помпеу Фабра. Её веса встроены в плеер и распространяются на условиях некоммерческого использования. [Файл лицензии модели](assets/MODEL-LICENSE.txt) · [Модель у авторов](https://essentia.upf.edu/models/feature-extractors/discogs-effnet/)
