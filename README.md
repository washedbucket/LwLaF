# LwLaF

[English](#lwlaf) · [Türkçe](#türkçe) · [Español](#español) · [Русский](#русский) · [中文](#中文) · [日本語](#日本語)

The Cascade application framework. An app is a runtime built once per platform plus a *pack* of its frontend and
manifest; a new version is a new pack, or a `.lwmod` holding only what changed. The backend registers commands and
events; the frontend calls them through `lwlaf.invoke` / `lwlaf.listen`, or the Tauri 2 (`__TAURI__.core.invoke`)
and Electron (`ipcRenderer`) names, so existing apps move over unchanged. Files are served in-process as
`app://localhost/...`: no local server, no open port.

The full description is in [lwlaf/README.md](lwlaf/README.md). The source is the documentation: every file starts with a comment that says what it does.

## Programs and downloads

- `lwlaf`: builds and packs apps.
- `lwlaf-runtime`: runs a pack.

Built for Windows, macOS, Linux, FreeBSD, NetBSD and OpenBSD. Releases: <https://github.com/washedbucket/LwLaF/releases>. Website: <https://cascade-rs.com>.

License: BSD 3-Clause, see [LICENSE.md](LICENSE.md).

---

## Türkçe

### LwLaF

Cascade uygulama çatısı. Bir uygulama, platform başına bir kez derlenen bir çalışma zamanı ile ön yüzünün ve manifestinin bir *paketi*nden oluşur; yeni bir sürüm, yalnızca değişenleri içeren yeni bir paket veya `.lwmod` dosyasıdır. Arka uç komutları ve olayları kaydeder; ön yüz bunları `lwlaf.invoke` / `lwlaf.listen` veya Tauri 2 (`__TAURI__.core.invoke`) ve Electron (`ipcRenderer`) adlarıyla çağırır; böylece mevcut uygulamalar hiçbir değişiklik yapmadan taşınabilir. Dosyalar süreç içinde `app://localhost/...` adresinden sunulur: yerel sunucu yok, açık port yok.

Tam açıklama [lwlaf/README.md](lwlaf/README.md) dosyasındadır. Kaynak kod belgelendirmedir: her dosya ne yaptığını anlatan bir yorumla başlar.

### Programlar ve indirmeler

- `lwlaf`: uygulamaları derler ve paketler.
- `lwlaf-runtime`: bir paketi çalıştırır.

Windows, macOS, Linux, FreeBSD, NetBSD ve OpenBSD için derlenir. Sürümler: <https://github.com/washedbucket/LwLaF/releases>. Web sitesi: <https://cascade-rs.com>.

Lisans: BSD 3-Clause, bkz. [LICENSE.md](LICENSE.md).

---

## Español

### LwLaF

El framework de aplicaciones de Cascade. Una aplicación es un entorno de ejecución que se compila una vez por plataforma más un *paquete* con su frontend y su manifiesto; una nueva versión es un nuevo paquete, o un `.lwmod` que contiene solo lo que cambió. El backend registra comandos y eventos; el frontend los llama mediante `lwlaf.invoke` / `lwlaf.listen`, o con los nombres de Tauri 2 (`__TAURI__.core.invoke`) y Electron (`ipcRenderer`), así que las aplicaciones existentes migran sin cambios. Los archivos se sirven dentro del proceso como `app://localhost/...`: sin servidor local ni puerto abierto.

La descripción completa está en [lwlaf/README.md](lwlaf/README.md). El código fuente es la documentación: cada archivo empieza con un comentario que explica lo que hace.

### Programas y descargas

- `lwlaf`: compila y empaqueta aplicaciones.
- `lwlaf-runtime`: ejecuta un paquete.

Compilado para Windows, macOS, Linux, FreeBSD, NetBSD y OpenBSD. Versiones: <https://github.com/washedbucket/LwLaF/releases>. Sitio web: <https://cascade-rs.com>.

Licencia: BSD 3-Clause, véase [LICENSE.md](LICENSE.md).

---

## Русский

### LwLaF

Фреймворк приложений Cascade. Приложение — это среда выполнения, собранная один раз на платформу, плюс *пакет* с его фронтендом и манифестом; новая версия — это новый пакет или `.lwmod`, содержащий только изменившееся. Бэкенд регистрирует команды и события; фронтенд вызывает их через `lwlaf.invoke` / `lwlaf.listen` или через имена Tauri 2 (`__TAURI__.core.invoke`) и Electron (`ipcRenderer`), так что существующие приложения переносятся без изменений. Файлы отдаются внутри процесса по адресу `app://localhost/...`: без локального сервера и без открытого порта.

Полное описание находится в [lwlaf/README.md](lwlaf/README.md). Исходный код является документацией: каждый файл начинается с комментария, который объясняет, что он делает.

### Программы и загрузки

- `lwlaf`: собирает и упаковывает приложения.
- `lwlaf-runtime`: запускает пакет.

Собирается для Windows, macOS, Linux, FreeBSD, NetBSD и OpenBSD. Релизы: <https://github.com/washedbucket/LwLaF/releases>. Сайт: <https://cascade-rs.com>.

Лицензия: BSD 3-Clause, см. [LICENSE.md](LICENSE.md).

---

## 中文

### LwLaF

Cascade 应用框架。应用由每个平台构建一次的运行时加上其前端和清单的*包*组成；新版本即一个新包，或仅包含变更内容的 `.lwmod`。后端注册命令和事件；前端通过 `lwlaf.invoke` / `lwlaf.listen` 调用它们，也可以使用 Tauri 2（`__TAURI__.core.invoke`）和 Electron（`ipcRenderer`）的名称，因此现有应用无需修改即可迁移。文件在进程内以 `app://localhost/...` 提供：无需本地服务器，也不开放端口。

完整说明见 [lwlaf/README.md](lwlaf/README.md)。源代码即文档：每个文件开头都有一段注释，说明该文件的用途。

### 程序与下载

- `lwlaf`：构建并打包应用。
- `lwlaf-runtime`：运行一个包。

支持 Windows、macOS、Linux、FreeBSD、NetBSD 和 OpenBSD。发布版本：<https://github.com/washedbucket/LwLaF/releases>。网站：<https://cascade-rs.com>。

许可证：BSD 3-Clause，见 [LICENSE.md](LICENSE.md)。

---

## 日本語

### LwLaF

Cascade のアプリケーションフレームワークです。アプリは、プラットフォームごとに一度ビルドされるランタイムと、フロントエンドおよびマニフェストをまとめた*パック*から構成されます。新しいバージョンは新しいパック、または変更された部分だけを含む `.lwmod` です。バックエンドはコマンドとイベントを登録し、フロントエンドは `lwlaf.invoke` / `lwlaf.listen`、または Tauri 2（`__TAURI__.core.invoke`）と Electron（`ipcRenderer`）の名前を使って呼び出します。そのため既存のアプリは変更なしで移行できます。ファイルはプロセス内から `app://localhost/...` として配信されます。ローカルサーバーもポートの公開もありません。

詳しい説明は [lwlaf/README.md](lwlaf/README.md) にあります。ソースコードがそのままドキュメントです。すべてのファイルは、そのファイルの役割を説明するコメントで始まります。

### プログラムとダウンロード

- `lwlaf`：アプリをビルドしてパックします。
- `lwlaf-runtime`：パックを実行します。

Windows、macOS、Linux、FreeBSD、NetBSD、OpenBSD 向けにビルドできます。リリース：<https://github.com/washedbucket/LwLaF/releases>。ウェブサイト：<https://cascade-rs.com>。

ライセンス：BSD 3-Clause。詳細は [LICENSE.md](LICENSE.md) を参照してください。
