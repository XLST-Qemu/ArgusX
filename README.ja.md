<div align="center">

<img src="resources/logo.svg" width="112" height="112" alt="ArgusX のロゴ">

# ArgusX

**高速・簡潔・上級者向けのネイティブ Windows タスク マネージャー**

[简体中文](README.md) · [繁體中文](README.zh-TW.md) · [English](README.en.md) · [Español](README.es.md) · [Deutsch](README.de.md) · **日本語** · [한국어](README.ko.md) · [Français](README.fr.md) · [Русский](README.ru.md)

[![動作環境](https://img.shields.io/static/v1?label=%E5%8B%95%E4%BD%9C%E7%92%B0%E5%A2%83&message=Windows+10+%2F+11+(x64+%C2%B7+ARM64)&color=0078D4)](#system-requirements)
[![ライセンス](https://img.shields.io/static/v1?label=%E3%83%A9%E3%82%A4%E3%82%BB%E3%83%B3%E3%82%B9&message=AGPL-3.0-or-later&color=A42E2B&logo=gnu&logoColor=white)](LICENSE)

[機能](#features) · [ダウンロード](#download) · [ソースからのビルド](#build-from-source) · [ショートカット](#keyboard-shortcuts) · [ドキュメント](#documentation)

</div>

<br>

<img src="docs/images/screenshot-en-black.png" width="1000" alt="OLED ピュア ブラック テーマの ArgusX プロセス ページ。アプリ別グループ、上部のリソース概要、プロセス詳細を表示。">

<br>

**ArgusX** は、純粋で高速なシステム診断とプロセス管理に特化したネイティブ Windows タスク マネージャーで、オープンソースの [Argus](https://github.com/Ray-lea/Argus)（`AGPL-3.0-or-later`）から派生・進化したプロジェクトです。Rust から Windows ネイティブ API を直接呼び出し、GPUI Kit のネイティブ コンポーネントで構築。低負荷・高フレームレートを保ちながら、スケジューラ制御、DPC/ISR 遅延分析、VRAM 診断、メモリ クリーニングとメモリ ガード、メモリ タイミング、XLST-ACE 連携、4 合 1 プロセス インスペクター、三段構成のスタートアップ管理を搭載しています。

## ✨ 機能

### 🚀 ArgusX 独自の拡張機能

> 以下は Argus に対する ArgusX の拡張機能です。スクリーンショットはすべて内蔵の OLED ピュア ブラック テーマで撮影しています（英語 UI）。

<table>
<tr>
<td width="50%" valign="top"><img src="docs/images/features/governor-en.png" width="390" alt="スケジューラ ページ：XLST-ACE 連携、プロファイル スロット、プロセス別ルール、ガバナンス ログ"><br><b>スケジューラとゲーム モード</b>: 4 つのプロファイル スロットとプロセス別ルール（優先度、アフィニティ、CPU Sets、効率モード、I/O・メモリ優先度、Job Object による CPU／メモリのハード上限、条件付き遅延トリガー、コア分離とアフィニティ マスク）。三段階 ProBalance、ゲーム モードのロスレス ロールバック、ドライラン、ガバナンス ログを備え、XLST-ACE を検出して競合時は譲るかワンクリックで連携します。</td>
<td width="50%" valign="top"><img src="docs/images/features/dpc-en.gif" width="390" alt="DPC 遅延ページ：リアルタイムの ISR、DPC、Timer DPC、Threaded DPC、スケジューラ ウェイク遅延"><br><b>DPC / ISR 遅延</b>: ページ表示中に ETW トレースを自動でウォームアップし、ISR、DPC、Timer DPC、Threaded DPC、スケジューラ ウェイク遅延をリアルタイム表示。ドライバーとルーチン単位の帰属、警告／重大しきい値、イベント統計、履歴、DPC/Timer Fix への導線を備え、ページを離れると収集を停止します。</td>
</tr>
<tr>
<td width="50%" valign="top"><img src="docs/images/features/vram-en.gif" width="390" alt="VRAM ページ：構成の内訳、トレンド グラフ、プロセス別トレンドとピーク"><br><b>VRAM 診断</b>: ディスクリート GPU と統合 GPU の共有予算を自動判別し、VRAM 構成の内訳、ページ内トレンドとピーク マーカー、プロセス別トレンドとピーク（既定では折りたたみ）、安全な VRAM 解放、プレッシャー通知、注目プロセスとの連携を提供します。</td>
<td width="50%" valign="top"><img src="docs/images/features/memory-en.gif" width="390" alt="メモリ クリーニング ページ：メモリ構成、クリーニング プリセット、対象項目、メモリ ガード"><br><b>メモリ クリーニングとメモリ ガード</b>: 物理メモリ構成と回収可能キャッシュの概要、やさしい／深い／ワーキング セットのみ／カスタムのプリセット、項目別のクリーニング対象とリスク表示。メモリ ガードは高負荷が続くときにバックグラウンドのワーキング セットを自動でトリムし、水位／タイマー自動クリーニング、ホットキーによるワンキー解放、XLST-ACE への譲歩に対応します。</td>
</tr>
<tr>
<td width="50%" valign="top"><img src="docs/images/features/memory-timing-en.png" width="390" alt="メモリ タイミング ページ：周波数、タイミング、PMIC、モジュール情報"><br><b>メモリ タイミング</b>: DDR5 SPD/PMIC と AMD UMC の情報から、メモリ周波数、FCLK/UCLK、プライマリ／セカンダリ タイミング、リフレッシュ／ターシャリ タイミング、PMIC の電圧・電流・電力、DRAM とモジュール情報、温度状態を表示。ワンクリック更新と生データ表示も可能です。</td>
<td width="50%" valign="top"><img src="docs/images/features/processes-en.gif" width="390" alt="プロセス ページ：アプリ、プロセス ツリー、リストの切り替えと検索"><br><b>プロセス管理と 4 合 1 インスペクター</b>: アプリ／プロセス ツリー／リスト表示、Windows／ピンイン順の名前ソート、ブラウザー子プロセスの説明、複数選択と一括操作、終了前の確認、Esc で最小化、最大 100 件の注目プロセス、プロセス ツリーマップ。4 合 1 インスペクターではスレッド、DLL モジュール、仮想メモリ マップ、待機チェーン（デッドロック／ハング ウィンドウ検出）を確認でき、ワーキング セット トリムと IFEO によるゼロオーバーヘッドのプログラム遮断にも対応します。</td>
</tr>
</table>

### 🧩 その他の独自・強化機能

<table>
<tr>
<td width="50%" valign="top"><b>三段構成のスタートアップ管理</b><br>スタートアップ、サービス、タスク スケジューラを 1 か所で管理。32/64 ビット レジストリ、スタートアップ フォルダー、アプリ パッケージ、自動起動サービス（再起動をまたいで元の開始種類を記憶）、トリガー列付きのスケジュール タスクに対応し、ファイル欠落の検出とワンクリック修復を提供します。</td>
<td width="50%" valign="top"><b>サービス・接続・USB デバイス</b><br>サービス ページのピンイン頭文字ジャンプ、接続ページのポート検索と切断、ディスク ページの USB リンク速度と USB ブリッジ NVMe の状態表示。</td>
</tr>
<tr>
<td width="50%" valign="top"><b>タスク マネージャーの置き換え</b><br>システムのタスク マネージャーを置き換えて Ctrl+Shift+Esc に応答。保護ディレクトリの単一ファイル欠落検出とワンクリック修復に対応します。</td>
<td width="50%" valign="top"><b>軽量ネイティブ トレイと外観</b><br>CPU 使用率をリアルタイム表示するネイティブ Win32 トレイ アイコンと右クリック メニュー、トレイ アイコンの非表示、ライト／ダーク／OLED ピュア ブラック、Mica 素材、9 言語の UI。</td>
</tr>
<tr>
<td width="50%" valign="top"><b>設定可能な更新とオンデマンド権限</b><br>`resources/app.json` で独自リポジトリと Minisign 公開鍵を設定（未設定時は完全オフライン）。オプションの特権サービスを有効にすると、メイン UI を昇格せずにシステム操作を実行できます。</td>
<td width="50%" valign="top"><b>細部の改善</b><br>右クリックからのルール／優先度変更、複数選択と一括操作、ブラウザー子プロセスの説明、終了前の確認、Esc で最小化、サービスのピンイン頭文字検索、最大 100 件の注目プロセス、プロセス ツリーマップ、Windows／ピンイン順の名前ソート、トレイ アイコン非表示、タスク スケジューラのトリガー列など。</td>
</tr>
</table>

### 🪟 基本機能

プロセス、パフォーマンス、履歴、ファイル ロック、接続、サービス、スタートアップ、設定、About の基本ページを備え、検索、並べ替え、複数選択、一括操作、プロセス ツリーの終了、ライト／ダーク／OLED ピュア ブラック テーマ、9 言語の UI に対応します。

## 📦 ダウンロード

[GitHub Releases](https://github.com/XLST-Qemu/ArgusX/releases) にあります。

| ファイル | 内容 |
| --- | --- |
| `ArgusX_<version>_x64-setup.exe` / `ArgusX_<version>_arm64-setup.exe` | **インストーラー版（推奨）。** 全ユーザー向けに `Program Files` へインストールします。インストールと更新には管理者の承認が必要です。アプリ内更新に対応します。 |
| `ArgusX_<version>_x64.exe` / `ArgusX_<version>_arm64.exe` | **ポータブル版。** 単一の実行ファイルから起動し、設定と履歴をインストーラー版と共有します。自動更新には対応していません。 |
| `SHA256SUMS.txt` | 配布ファイルの SHA-256 チェックサム。 |

[コード署名ポリシー](#code-signing-policy) · [プライバシー ポリシー（英語）](PRIVACY.md#english)

<a id="system-requirements"></a>

## 💻 動作環境

- **OS**：Windows 10 22H2（ビルド 19045）以降、Windows 11 を含む。x64 および ARM64 に対応。
- **グラフィックス**：DirectX 11 に対応したグラフィックス デバイスとドライバー。

確認済みの Windows バージョン、機能差、権限要件は、[互換性の説明](docs/guide/hardware-data.md#系统兼容范围)（中国語）を参照してください。

<a id="build-from-source"></a>

## 🔧 ソースからのビルド

必要な環境：

- Rust `stable-x86_64-pc-windows-msvc` または `stable-aarch64-pc-windows-msvc` ツールチェーン（1.100.0 以降）。
- Node.js 26.13.1 以降の 26.x、または 24.22.3 以降の 24.x LTS、および pnpm 12.18.0。
- Visual Studio Build Tools の「C++ によるデスクトップ開発」ワークロード。

リポジトリのルート ディレクトリで PowerShell から実行します。

```powershell
.\start.bat           # 開発モード：Rust とリソースの変更時に再ビルド・再起動。失敗時は既存のインスタンスを維持
.\start.bat build     # リリース ビルド：target\release\argusx.exe を生成
```

コードのチェック、インストーラーの作成、キャッシュの削除は、[開発ガイド](docs/development/README.md)（中国語）を参照してください。

<a id="keyboard-shortcuts"></a>

## 🔑 キーボード ショートカット

| 操作 | キー |
| --- | --- |
| ページの切り替え | <kbd>Ctrl</kbd>+<kbd>1</kbd> … <kbd>Ctrl</kbd>+<kbd>8</kbd> |
| 次 / 前のページ | <kbd>Ctrl</kbd>+<kbd>Tab</kbd> / <kbd>Ctrl</kbd>+<kbd>Shift</kbd>+<kbd>Tab</kbd> |
| プロセスの検索 | <kbd>Ctrl</kbd>+<kbd>F</kbd> |
| 更新の一時停止 | <kbd>Ctrl</kbd> を押している間は停止し、離すと再開（プロセス・パフォーマンス ページ） |
| 詳細を開く | <kbd>Enter</kbd> |
| タスクの終了 | <kbd>Alt</kbd>+<kbd>E</kbd> または <kbd>Delete</kbd>。<kbd>Shift</kbd>+<kbd>Delete</kbd> は確認を省略 |
| ウィンドウの表示・非表示（グローバル） | <kbd>Ctrl</kbd>+<kbd>Alt</kbd>+<kbd>Esc</kbd> |

全一覧は **設定 → キーボード ショートカット → ショートカットを表示** から確認できます。詳しい操作は、[利用ガイド](docs/guide/README.md)（中国語）を参照してください。

<a id="documentation"></a>

## 📚 ドキュメント

| ドキュメント | 内容 |
| --- | --- |
| [はじめに](docs/start/quick-start.md) | クイック スタート、ArgusX の概要、インストールと更新、Windows タスク マネージャーとの比較 |
| [利用ガイド](docs/guide/README.md) | 画面と操作、通知領域とショートカット、設定、ハードウェア データの取得元と制限 |
| [開発ガイド](docs/development/README.md) | 環境とコマンド、ビルドとキャッシュ、性能の基準と測定方法 |
| [アーキテクチャ](docs/architecture/README.md) | システム構成、データ フロー、技術構成、各モジュールの役割 |
| [設計](docs/design/README.md) | 設計方針、グラフのアニメーション、ウィンドウの外観とマテリアル |
| [既知の問題](docs/known-issues.md) | 現行バージョンの制限事項 |
| [更新履歴](changelog/ja-JP.md) | 各バージョンの詳細な変更内容 |

## 🤝 貢献

Issue や Pull Request を歓迎します。[貢献ガイド](.github/CONTRIBUTING.md)（中国語）を確認してから参加してください。セキュリティ上の問題は、[セキュリティ ポリシー](.github/SECURITY.md)（中国語）に従って非公開で報告してください。

<a id="roadmap"></a>

## 🧭 ロードマップ

完了した項目と全体計画は、[ロードマップ](docs/roadmap.md)（中国語）にまとめています。現在進行中、または予定している主な項目は次のとおりです。

- [ ] **ハードウェア センサーの拡充**：公式 PawnIO ドライバーを利用して、コンシューマー向けハードウェアの対応範囲を拡大。[現在の対応範囲](docs/guide/hardware-data.md)（中国語）を参照。
- [ ] **ショートカットの拡張**：左右の修飾キーの区別、修飾キーのみの組み合わせ、通常キー 2 つの組み合わせに対応。

## 🙏 謝辞

ArgusX は次のオープンソース プロジェクトを利用しています。

| プロジェクト | 用途 |
| --- | --- |
| [Argus](https://github.com/Ray-lea/Argus) | Upstream Windows Task Manager (`AGPL-3.0-or-later`, © 2026 Argus contributors) |
| [GPUI Kit](https://gpui-kit.com/) | ネイティブなデスクトップ部品、ウィンドウ、表、グラフ |
| [windows-rs](https://github.com/microsoft/windows-rs) | Windows ネイティブ API の Rust バインディング |
| [Biome](https://biomejs.dev/)、[NSIS](https://nsis.sourceforge.io/) | 開発時のチェックと Windows 向けパッケージ作成 |
| [serde](https://serde.rs/)、[reqwest](https://github.com/seanmonstar/reqwest) などの Rust crate | シリアル化、ネットワーク通信などの基盤機能 |
| [PawnIO](https://pawnio.eu/)、[PawnIO.Modules](https://github.com/namazso/PawnIO.Modules) | 任意のカーネル センサーに使う署名済みドライバーとデータ収集モジュール |
| [ZenStates-Core](https://github.com/irusanov/ZenStates-Core)、[LibreHardwareMonitor](https://github.com/LibreHardwareMonitor/LibreHardwareMonitor)、[GNR-SMU](https://github.com/Kyworn/gnr-smu) | AMD SMU テーブルなど、CPU レジスター構成の参考資料 |
| [Intel IGCL](https://github.com/intel/drivers.gpu.control-library)、[AMD ADL](https://github.com/GPUOpen-LibrariesAndSDKs/display-library) | GPU テレメトリ インターフェース |

第三者コンポーネントとライセンス表記の全一覧は [THIRD-PARTY-NOTICES.txt](THIRD-PARTY-NOTICES.txt) にあります。

<a id="license"></a>

## 📄 ライセンス

ArgusX は、[GNU Affero General Public License](LICENSE) バージョン 3、または任意のそれ以降のバージョン（`AGPL-3.0-or-later`）で公開する自由ソフトウェアです。

<div align="center">
<br>
<sub>ArgusX · Windows 用タスク マネージャー · © 2026 Argus contributors</sub>
</div>
