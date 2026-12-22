# Yagra Census

Yagra Suite の CMDB です。拠点・機器・IPAM・回線・サービス・ライセンスを、観測した事実を土台に管理します。*Census reflects reality. You add meaning.*

> ステータス: 開発の初期段階です。まだ使える機能はありません。

## インストール

必要なもの：Docker と Compose、x86-64 の機械。リリースから `docker-compose.deploy.yml` と
`census.env.example` を取り、空のディレクトリに置きます。イメージが非公開の間は、`read:packages` の権限を持つ
GitHub のトークンで 1 回サインインしておきます：`docker login ghcr.io`。

```sh
cp census.env.example .env && chmod 600 .env     # CENSUS_IMAGE_TAG と CENSUS_DB_PASSWORD を入れる
docker compose -f docker-compose.deploy.yml up -d
```

画面は http://localhost:8280 です。Census にはまだ HTTPS がありません。ネットワークから使うときは、ポートを
開く（`CENSUS_WEB_BIND`）のではなく、証明書を持つリバースプロキシを前に置いてください。手元の変更は `.env` と
`docker-compose.local.yml` に書きます。`docker-compose.deploy.yml` はリリースの一部です。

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
census-core のログに 1 回だけ出します。ポートはすべて 127.0.0.1 にだけ開いています。

## ライセンス

AGPL-3.0-only。[LICENSE](LICENSE) を参照してください。
