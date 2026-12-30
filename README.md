# Cliotheca

背景制作のためのアセット管理ソフト（Windows 11 向け）。

## Windows テスト版の共有

`main` に変更を push すると、GitHub Actions が Windows 向け Release ビルドを作成し、次の実行ファイルを `target/release/` にコミットします。

- `cliotheca.exe` — 起動用
- `clio-helper.exe`、`clio-thumbnailer.exe`、`clio-viewer.exe` — 同じフォルダーに置く補助プログラム

テスターは GitHub Desktop でリポジトリを一度 Clone します。更新時は **Fetch origin** の後、表示される **Pull origin** を実行してください。ビルド完了後の更新を取り込んでから、リポジトリ内の `target/release/cliotheca.exe` を起動します。更新前にアプリを終了してください。

開発者はソース変更を `main` に push し、Actions のビルドと実行ファイル更新コミットの完了を確認します。ビルドに失敗した場合は前の実行ファイルが残ります。Actions から `main` へのコミットが許可されている必要があります。非公開リポジトリの場合はテスターにアクセス権を付与してください。

ローカルでビルドする場合は `cargo build --release --locked --workspace` を実行します。テスト版の実行ファイルは Git で管理されるため、ローカルビルド後に GitHub Desktop に変更が表示されることがあります。
