# Yagra Census

Yagra Suite の CMDB です。拠点・機器・IPAM・回線・サービス・ライセンスを、観測した事実を土台に管理します。*Census reflects reality. You add meaning.*

> ステータス: 開発の初期段階です。まだ使える機能はありません。

## 開発

必要なもの：Rust（1.90 以上）、Node.js 24、Docker（Docker Desktop か WSL の Docker）。

コンテナで全部を動かす：

```sh
docker compose up -d --build         # 画面は http://localhost:8280
```

チェックアウトから動かす：

```sh
docker compose up -d postgres        # PostgreSQL は localhost:55433
cargo run --bin census-core          # API は :8180
cd web && npm ci && npm run dev      # 画面は http://localhost:5180
```

初めて起動すると、アカウント `admin` ができます。パスワードは `CENSUS_ADMIN_PASSWORD`、無ければ乱数を作って
census-core のログに 1 回だけ出します。まだ HTTPS が無いので、ポートはすべて 127.0.0.1 にだけ開いています。

## ライセンス

AGPL-3.0-only。[LICENSE](LICENSE) を参照してください。
