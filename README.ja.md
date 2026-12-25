# Yagra Census

Yagra Suite の CMDB です。拠点・機器・IPAM・回線・サービス・ライセンスを、観測した事実を土台に管理します。*Census reflects reality. You add meaning.*

> ステータス: v0.1.2 — サインインの守りの強化、署名付きのビルド記録がある公開イメージ

## インストール

必要なもの：Docker と Compose、x86-64 の機械。リリースから `docker-compose.deploy.yml` と
`census.env.example` を取り、空のディレクトリに置きます。イメージは公開されているので、サインインは要りません。

```sh
cp census.env.example .env && chmod 600 .env     # CENSUS_IMAGE_TAG と CENSUS_DB_PASSWORD を入れる
docker compose -f docker-compose.deploy.yml up -d
```

画面は http://localhost:8280 です。Census にはまだ HTTPS がありません。ネットワークから使うときは、ポートを
開く（`CENSUS_WEB_BIND`）のではなく、証明書を持つリバースプロキシを前に置いてください。その
アドレスを `CENSUS_TRUSTED_PROXIES` に書くと、誰かのサインインの失敗でほかの人が待たされなくなります。手元の変更は `.env` と
`docker-compose.local.yml` に書きます。`docker-compose.deploy.yml` はリリースの一部です。

## AI アプリ（MCP）と API

Census は [MCP](https://modelcontextprotocol.io/)（AI アプリが外の道具を呼ぶための共通の約束）のサーバーを持っています。
場所は、画面と同じアドレスの `/mcp` です。AI アプリは台帳を調べられます。変更はできません。

1. **設定 › API トークン** で、**MCP（AI アプリ）** にチェックを入れ、**読むだけ** のトークンを作ります。
2. アドレスとトークンを AI アプリに登録します。Claude Code の場合：

   ```sh
   claude mcp add --transport http yagra-census http://localhost:8280/mcp \
     --header "Authorization: Bearer <token>"
   ```

- ツールの答えは、つないだ AI の提供元へ送られます。名前・アドレス・人のメールアドレスも含みます。
- Census にはまだ HTTPS がありません。ほかの機械から使うときは、証明書を持つリバースプロキシを前に置かないと、
  トークンが暗号化されずに流れます。
- 監査ログ・利用者・トークン・サインインの設定は、MCP からは読めません。
- `.env` に `CENSUS_ENABLE_MCP=false` と書くと止まります。`CENSUS_MCP_ALLOWED_HOSTS` で、受け付けるホスト名を
  絞れます。

REST API は `/api/v1` にあります。仕様（OpenAPI 3.1）は `/api/v1/openapi.json` で読めます。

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

## コントリビューション

バグ報告・機能の要望・質問は [GitHub Issues](https://github.com/horryworks/Yagra-Census/issues) で歓迎します。
**Pull Request は、現時点では受け付けていません。** 詳しくは [CONTRIBUTING.md](CONTRIBUTING.md)（英語）にあります。

## ライセンス

AGPL-3.0-only。[LICENSE](LICENSE) を参照してください。
