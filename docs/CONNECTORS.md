# Connectors: the next batch of codemode adapters

Design only, 2026-12-24. No adapter code was written. Rows it serves in [ROADMAP.md](ROADMAP.md): "Many more codemode connectors
(Shopify first)". The adapter standard is in
[crates/adapters/MAIN/codemode/adapters/README.md](../crates/adapters/MAIN/codemode/adapters/README.md).

User wish (2026-12-24, paraphrased): several times more connectors in codemode, Shopify for sure, and others. Shop and money
first. AI and graphics providers stay in `openapi`; git hosting stays in gitforge (a separate MCP server used by cross-usage).

Reading rule: a fact carries the docs page it was read from. `NOT CHECKED` means the page could not be read here (it renders
with JavaScript, answered 404, or does not say) and nothing is guessed. Pages were read on 2026-12-24 with WebFetch, WebSearch
and `adapters.context7`. No service was called, no key was used.

## 1. What the host can do today (read from the source)

These facts decide which services are cheap to build.

| Fact | Source | Effect |
|---|---|---|
| Auth kinds: `none`, `bearer`, `header`, `query`, `basic`, `oauth` | `src/adapters.rs` (manifest check), `src/omni.rs` | Static tokens fit now. |
| `basic` sends one variable as the whole `user:password` | `src/omni.rs` line 453 | Twilio, WooCommerce, Zendesk, Mailchimp keep one key name that holds `user:secret`. |
| `oauth` only knows the `refresh_token` grant; `client_id` and `client_secret` go in the form body; the new refresh token is not stored | `src/omni.rs` `bearer()` | Services that want HTTP Basic client auth (PayPal, Xero, eBay, Allegro, QuickBooks), the client-credentials grant (PayPal, Xero, Shopify Dev Dashboard) or rotating refresh tokens (Allegro, QuickBooks, Xero) need host work first. |
| `oauth` sends `Authorization: Bearer` | `src/omni.rs` line 454 | Shopify wants `X-Shopify-Access-Token`; needs a `header` option. |
| `base_env` is one full URL from a host variable, checked against `hosts` as `$VAR` | `src/omni.rs` `base_of`, `hosts_ok`; `searxng` | Per-account hosts (Shopify, WooCommerce, Jira, Zendesk, Fakturownia, Mailchimp) work now. |
| `guard`: every POST, PUT, PATCH, DELETE needs `confirm`, except paths in `read_post` | `src/omni.rs` line 424 | GraphQL (Shopify, Linear) and BaseLinker send reads and writes to one path with POST; the host cannot tell them apart (section 5, H2). |
| A script may set only the headers `content-type accept prefer notion-version anthropic-version mcp-protocol-version mcp-session-id`; a manifest `headers` map sets fixed ones | `src/omni.rs` line 68 | `Square-Version`, `Notion-Version` style headers go in the manifest. |
| A stored key value is printable ASCII without blanks or quotes, at most 4096 characters | `src/keys.rs` `MAX_VALUE`, value check | `Bot <token>` (Discord) and Trello's `OAuth key=..., token=...` header cannot be typed in the dashboard (H3, H6). |
| Settable key names are the names in the manifests (`auth` fields ending in `env`, `base_env`), 3 to 64 characters of `A-Z 0-9 _`, no `PATH`, no `LD_` | `src/keys.rs` `allowed()`, `name_ok` | There is no list in `keys.rs` to edit. A new adapter's names become settable by its manifest alone. The roadmap counts 19 settable names today. |
| An adapter id is `a-z0-9`, equals its folder and must not equal a provider name of `omniapi/providers.json` | adapters README, `src/adapters.rs` | Collisions with the old `rest:*` rows: `linear`, `sentry`, `resend`, `cloudflare`, `stripe`, `vercel` (there `vercel` is the AI gateway, the REST row is `vercel_api`). Default: the new adapter takes the id and the old row is removed in the same change, with the e2e counts. Those rows already use the key names `LINEAR_API_KEY`, `SENTRY_AUTH_TOKEN`, `RESEND_API_KEY`, `CLOUDFLARE_API_TOKEN`, `STRIPE_API_KEY`, `VERCEL_TOKEN`; keep them so nothing has to be typed again. |
| A write name in `writes` matches `^[a-z]+$` | `adapters/test/manifest.test.ts` | `update`, `stock`, `note`; no camelCase. |

## 2. Ranked candidates (38)

Rank is user value first: money and shop, then the tools around a shop owner. `A` is an adapter, `MCP` is the official MCP
server used by cross-usage (`tools.NAME.*` in a script, combined with adapters in one run, like gitforge). `Batch` is the build
batch of section 4. `H1` to `H6` are the host changes of section 5.

| # | Id | Class | Decision | Batch | Needs |
|---|---|---|---|---|---|
| 1 | shopify | shop | A | 2 | H2 (H1 for new apps) |
| 2 | stripe | payments | MCP | none | none |
| 3 | paypal | payments | A | 2 | H1 |
| 4 | baselinker | shop, orders hub | A | 2 | H2 |
| 5 | woocommerce | shop | A | 1 | none |
| 6 | inpost | shipping | A | 1 | none |
| 7 | fakturownia | accounting | A | 1 | none |
| 8 | allegro | marketplace | A | 7 | H1, H4 |
| 9 | xero | accounting | A | 2 | H1 |
| 10 | square | payments, POS | A | 1 | none |
| 11 | quickbooks | accounting | A | 7 | H1, H4 |
| 12 | etsy | marketplace | A | 7 | H4 |
| 13 | ebay | marketplace | A | 7 | H1, H4 |
| 14 | p24 (Przelewy24) | payments | A | 6 | docs not read |
| 15 | wise | payments, banking | A | 6 | none |
| 16 | linear | project | A | 2 | H2 |
| 17 | jira | project | A | 3 | none |
| 18 | asana | project | A | 3 | none |
| 19 | clickup | project | A | 3 | none |
| 20 | airtable | project, data | A | 3 | none |
| 21 | trello | project | A | 6 | H6 |
| 22 | hubspot | CRM | A | 3 | none |
| 23 | pipedrive | CRM | A | 4 | none |
| 24 | zendesk | support | A | 4 | none |
| 25 | intercom | support | MCP | none | none |
| 26 | twilio | messaging | A | 4 | none |
| 27 | resend | e-mail | A | 4 | none |
| 28 | mailchimp | e-mail marketing | A | 4 | none |
| 29 | discord | messaging | A | 6 | H3 |
| 30 | telegram | messaging | A | 6 | H5 |
| 31 | cloudflare | CDN, DNS | A | 5 | none |
| 32 | vercel | hosting | A | 5 | none |
| 33 | sentry | devops | A | 5 | none |
| 34 | supabase | database | MCP | none | none |
| 35 | posthog | analytics | A | 5 | none |
| 36 | plausible | analytics | A | 5 | none |
| 37 | dropbox | storage | A | 6 | docs not read |
| 38 | calendly | booking | MCP | none | auth not read |

Per class: shop and money 15 (14 adapters, stripe is MCP), project 6, CRM and support 4 (intercom is MCP), messaging 5,
hosting and devops 4 (supabase is MCP), analytics 2, storage and booking 2 (calendly is MCP). Totals: 38 services, 34
adapters, 4 MCP servers by cross-usage.

Left out on purpose: Google and Microsoft services (done), Slack and Notion (done), git hosting (gitforge), AI and graphics
providers (`openapi`), Amazon SP-API and S3-compatible storage (S3 needs request signing, which the host does not do; a signing
auth kind would be a host change of its own, not in this batch), Salesforce and Zoho (not read).

## 3. The services

Format per service: what it does; reads; writes (always a plan until `confirm: true`); auth and key names; host; limit; cost and
terms; decision; docs read. Cost lines say NOT CHECKED when the pages read do not give a price: most services here sell a plan
and the API comes with it, but that was not read.

### Shop and money

**1. shopify** - Admin GraphQL API of one store. Full design in section 3a.

**2. stripe** - payments.
- Reads: any `GET` of the Stripe API (customers, charges, PaymentIntents, invoices, subscriptions, balance, disputes, payouts).
  Writes: any `POST`/`DELETE`; a refund needs Stripe's own human confirmation in the Dashboard.
- Auth: `https://mcp.stripe.com` with OAuth, or an agent API key as `Authorization: Bearer`. Direct REST uses a secret or
  restricted key (`rk_`) in `Authorization`; `curl -u key:` is the documented form. Starting 2027-01-11 the MCP server refuses
  full-access keys and non-agent restricted keys (401).
- Host `api.stripe.com` (REST), `mcp.stripe.com` (MCP). Limits: 100 requests a second live, 25 in a sandbox, 25 a second per
  endpoint, Search API 20 reads a second; 429 carries `Stripe-Rate-Limited-Reason`. Read allocation: an average of 500 reads
  per transaction over 30 days, at least 10,000 reads a month; writes have no allocation.
- Cost and terms: no API fee on the pages read; NOT CHECKED.
- Decision: MCP with cross-usage. It has a bearer path (agent key), 100 REST methods behind `stripe_api_read` and
  `stripe_api_write`, and a human confirmation for refunds on Stripe's side. A raw `stripe` row already exists in
  `omniapi/providers.json` (`STRIPE_API_KEY`) for plain reads.
- Docs read: https://docs.stripe.com/rate-limits, https://docs.stripe.com/keys, https://docs.stripe.com/mcp

**3. paypal** - payments.
- Reads: transaction search and order, invoice and dispute reads (endpoint paths NOT CHECKED). Writes: create and send an
  invoice (plans).
- Auth: OAuth2 client credentials. `POST /v1/oauth2/token` with HTTP Basic `client_id:client_secret`, form
  `grant_type=client_credentials`; the reply has `access_token`, `token_type: Bearer`, `expires_in` (the sample shows 31668
  seconds); calls send `Authorization: Bearer`. Keys: `PAYPAL_CLIENT_ID`, `PAYPAL_CLIENT_SECRET`.
- Host: token and API on `api-m.sandbox.paypal.com` (read for sandbox); the live host `api-m.paypal.com` is named on the page
  without a live token URL. Limit: the rate-limit page answered 404, NOT CHECKED.
- Cost and terms: NOT CHECKED.
- Decision: adapter, read first, after H1 (client credentials with Basic client auth). An official MCP server exists
  (`npx -y @paypal/mcp`, or `https://mcp.paypal.com/http`; remote auth is client id and secret as Bearer or a login flow);
  its tool list was not read. It stays the fallback.
- Docs read: https://developer.paypal.com/api/rest/authentication/, https://developer.paypal.com/tools/mcp-server/

**4. baselinker** - order and product hub of Polish shops (marketplaces, couriers, stock).
- Reads: `getOrders` (up to 100 a call), `getInventoryProductsList`, `getCouriersList`, `getPackageDetails`, `getLabel`.
  Writes: `addOrder`, `setOrderStatus` (`setOrderStatuses` up to 10,000 ids), `updateInventoryProductsStock` (up to 1,000
  products a call), `createPackage`, `runRequestParcelPickup`.
- Auth: token in header `X-BLToken` (`token` as a form field is deprecated). One endpoint, `POST /connector.php`, form fields
  `method` and `parameters` (JSON). Key `BASELINKER_TOKEN`, `auth.t` = `header`, name `X-BLToken`.
- Host `api.baselinker.com`. Limit: 100 requests a minute.
- Cost and terms: not on the page; NOT CHECKED.
- Decision: adapter. Reads and writes share one path, so the guard needs H2 (the rule looks at the `method` field).
- Docs read: https://api.baselinker.com/

**5. woocommerce** - the REST API of a WooCommerce store.
- Reads: orders, products, customers (`/wp-json/wc/v3/...`), order notes. Writes: order status and note, stock quantity of a
  product (the stock route itself was in the unread part of the page; NOT CHECKED).
- Auth: consumer key and secret over HTTPS as HTTP Basic (query string fallback `consumer_key`, `consumer_secret`). Keys:
  `WOOCOMMERCE_URL` (`base_env`, the store URL) and `WOOCOMMERCE_KEY` (`auth.t` = `basic`, value `ck_...:cs_...`).
- Host: the store's own domain. Pagination: default 10 a page, `per_page`, `page`; totals in `X-WP-Total` and `X-WP-TotalPages`;
  a maximum for `per_page` was not on the part read. Limit: none stated on the part read.
- Cost and terms: the page names none; WooCommerce is open source, the licence line was not read.
- Decision: adapter, no host change. Customer data (names, e-mail, address) hidden unless `pii: true`.
- Docs read: https://woocommerce.github.io/woocommerce-rest-api-docs/ (first 100,000 of 299,405 characters)

**6. inpost** - shipping with InPost (parcel lockers, couriers) through the ShipX API.
- Reads: `GET /v1/organizations/:organization_id/shipments`, tracking, organization statistics. Writes: create a shipment (the
  API is asynchronous: it answers `created` without `tracking_number`), label (plans).
- Auth: `Authorization: Bearer <token>`; the token and the organization id come from the operator's panel, and the token is
  requested through an InPost form. Keys: `INPOST_TOKEN`, organization id as an argument.
- Host: production host NOT CHECKED (a search result showed `api-shipx-pl.easypack24.net` for the old docs; the new wiki was
  not readable); sandbox `sandbox-api-shipx-pl.easypack24.net`. Limit and cost: NOT CHECKED. The docs pages found are older
  versions (1.23.0, 2021); check the current version before coding fields.
- Decision: adapter. Docs read: https://dokumentacja-inpost.atlassian.net/wiki/spaces/PL/pages/28639247/1.23.0+API+General+Information
  (through search results only; the wiki did not load for WebFetch)

**7. fakturownia** - invoices of a Polish accounting service.
- Reads: `GET /invoices.json` (filters `period`, `page`, `per_page` up to 100), `GET /invoices/{id}.json`, clients and products
  (paths not shown on the part read), PDF download. Writes: create (`POST /invoices.json`), update (`PUT`), send by e-mail,
  status change; `DELETE` is left out of the first wave.
- Auth: `Authorization: Bearer <API token>` (`api_token` in the URL still works, answers with a `Deprecation` header). Keys:
  `FAKTUROWNIA_URL` (`base_env`, `https://<account>.fakturownia.pl`), `FAKTUROWNIA_TOKEN`.
- Limit and cost: not stated on the page. Decision: adapter, no host change; `send` is the write with an outside effect, so its
  plan names the recipient address.
- Docs read: https://github.com/fakturownia/api

**8. allegro** - the Polish marketplace (offers, orders, shipments).
- Auth: OAuth2. Authorization code and device flows give user tokens; the client-credentials flow reaches only public
  resources (categories and the like). Access token 12 hours (`expires_in` 43199), refresh token up to 3 months, single use:
  each refresh returns a new refresh token and the old one works 60 more seconds. Token host `allegro.pl`
  (`/auth/oauth/token`), API host `api.allegro.pl`, required header `Accept: application/vnd.allegro.public.v1+json`, sandbox
  `allegro.pl.allegrosandbox.pl`.
- Limits: per resource (5 requests a second for category suggestions, 250,000 offer changes an hour on batch publish, a leaky
  bucket on product search); no general limit found. Cost and terms: NOT FOUND.
- Reads: orders, offers. Writes: offer price and stock, order status (plans). Keys `ALLEGRO_CLIENT_ID`,
  `ALLEGRO_CLIENT_SECRET`, `ALLEGRO_REFRESH_TOKEN`.
- Decision: adapter, but late: the refresh token rotates on every use, and the host does not store the new one (H4). Without
  H4 the second refresh fails.
- Docs read: https://developer.allegro.pl/documentation, https://developer.allegro.pl/tutorials/uwierzytelnianie-i-autoryzacja-zlq9e75GdIR

**9. xero** - accounting.
- Reads: invoices, contacts, bank transactions, reports. Writes: create draft invoice, contact (plans).
- Auth: custom connection with the client-credentials grant: `POST https://identity.xero.com/connect/token`, header
  `Authorization: Basic base64(client_id:client_secret)`, body `grant_type=client_credentials&scope=<space separated>`.
  Authorization-code apps: access token 30 minutes, refresh token 60 days, a new refresh token on each refresh, 30 minutes of
  grace for the old one. Keys: `XERO_CLIENT_ID`, `XERO_CLIENT_SECRET` (scopes go in the manifest, not in a key).
- Host: token host `identity.xero.com`; the API host and path were not on the pages read (NOT CHECKED).
- Limits per tenant: 5 calls in flight, 60 a minute, 1,000 a day on free plans and 5,000 a day on paid plans (calls to Xero's
  remote MCP server count in the same daily limit); app wide 10,000 a minute; headers `X-DayLimit-Remaining`,
  `X-MinLimit-Remaining`, `X-AppMinLimit-Remaining`. Price of custom connections: NOT CHECKED.
- Decision: adapter after H1. Xero also runs a remote MCP server (URL and tools NOT CHECKED).
- Docs read (through `adapters.context7`, the live pages render with JavaScript): developer.xero.com/documentation/guides/oauth2/limits,
  .../oauth2/custom-connections, .../oauth2/auth-flow, .../remote-mcp/overview

**10. square** - payments and point of sale.
- Reads: payments, orders, customers, catalog, locations. Writes: catalog item update, order note (plans). Refunds and
  payments are left out of the first wave.
- Auth: a personal access token (unrestricted for your own account) or OAuth; sent as `Authorization: Bearer`. Header
  `Square-Version` (the example shows `2024-07-17`; the current one was not read) goes in the manifest. A token of the wrong
  environment answers `AUTHENTICATION_ERROR`. Key `SQUARE_ACCESS_TOKEN`.
- Hosts `connect.squareup.com/v2`, sandbox `connect.squareupsandbox.com/v2`. Limits and cost: not on the pages read.
- Decision: adapter with the personal token. The official MCP server `https://mcp.squareup.com/mcp` is Beta, OAuth sign-in,
  production only, so it needs a browser login that a headless gateway cannot do.
- Docs read: https://developer.squareup.com/docs/build-basics/access-tokens, https://developer.squareup.com/docs/mcp

**11. quickbooks** - accounting (QuickBooks Online).
- Auth: OAuth 2.0 authorization code. Access token 3600 seconds; refresh token valid 100 days, rolling, with a maximum of five
  years (release note of Feb and June 2026), and the refresh token value changes about every 24 hours, so the newest one must be
  stored. Token host `oauth.platform.intuit.com` (not on the pages read); sandbox API host
  `sandbox-quickbooks.api.intuit.com` (seen in an SDK snippet), production host and the `realmId` path NOT CHECKED.
- Limits: 500 requests a minute per realm, 10 a second per realm and app; batch 40 a minute per realm and app, 30 payloads
  recommended per batch. Cost: NOT CHECKED.
- Reads: invoices, customers, reports (query endpoint). Writes: create invoice (plan).
- Decision: adapter, late (H1 and H4). Docs read (context7): developer.intuit.com/app/developer/qbo/docs/learn/limits-and-throttles,
  .../authentication-and-authorization/faq

**12. etsy** - marketplace.
- Auth: API key in header `x-api-key` (keystring) and, for anything needing a scope (`listings_w` and the like),
  `Authorization: Bearer <user id>.<oauth token>`; every OAuth flow needs PKCE. Hosts `api.etsy.com/v3` or `openapi.etsy.com/v3`
  (equivalent). Limits: queries per second and per day per API key, shown only in the developer portal; headers
  `x-limit-per-second`, `x-remaining-today` and others; 429 with `retry-after`. Refresh-token rotation and cost: NOT CHECKED.
- Reads: shop, listings, receipts. Writes: listing update (plan).
- Decision: adapter, late (needs a user token that the host refreshes; probably H4). Docs read:
  https://developers.etsy.com/documentation/essentials/rate-limits/ and the Etsy docs through context7

**13. ebay** - marketplace.
- Auth: token endpoint `POST https://api.ebay.com/identity/v1/oauth2/token` (sandbox `api.sandbox.ebay.com`), `Authorization:
  Basic base64(client_id:client_secret)`, form `grant_type`, `scope`. Mint limits per day: client credentials 1,000, authorization
  code 10,000, refresh token 50,000. An application token reaches public data (Browse); a seller's orders need a user token.
- API host, endpoints, per-call limits and cost: NOT CHECKED. Reads: orders, offers. Writes: none in the first wave.
- Decision: adapter, late (H1, H4). Docs read (context7): https://developer.ebay.com/develop/guides/authorization.md

**14. p24 (Przelewy24)** - Polish payment gateway.
- Docs: https://developers.przelewy24.pl/ rendered only its title. Hosts, auth, endpoints, limits and fees: NOT CHECKED. Read
  the docs through a browser tool before the batch; do not build from memory.

**15. wise** - banking and transfers.
- Auth: personal API token (a bearer JWT created under Settings, API tokens) for personal and small business accounts; "limited
  API access compared to OAuth tokens", and PSD2 restrictions apply in the EU and UK. Production base
  `https://api.wise.com/2026Q4` (the version is part of the path and changes by quarter), sandbox `https://api.wise-sandbox.com/2026Q4`.
- Reads: profiles, balances, activities. Writes: none (money movement stays out). Limits and cost: NOT CHECKED.
- Decision: adapter, read only. Key `WISE_API_TOKEN`; the base version goes in one constant. Docs read:
  https://docs.wise.com/api-docs/api-reference

### Project tools

**16. linear** - issues and projects (GraphQL).
- Reads: issues (filter, assignee, state), projects, teams, comments. Writes: create issue, comment, update issue state (plans).
- Auth: `https://api.linear.app/graphql`, personal key sent raw as `Authorization: <key>` (no `Bearer`; OAuth uses `Bearer`):
  `auth.t` = `header`, name `Authorization`. Key `LINEAR_API_KEY` (the name of the old `rest:dev` row).
- Limits: key traffic 2,500 requests and 3,000,000 complexity points an hour per user; OAuth 5,000 and 2,000,000; one query at
  most 10,000 points; headers `X-RateLimit-Requests-*`, `X-RateLimit-Complexity-*`, `X-Complexity`. Cost: NOT CHECKED.
- Decision: adapter on the shared `gql.ts` (section 4). An official MCP server exists at `https://mcp.linear.app/mcp`; its auth
  was not read. Needs H2 for the guard. Docs read: https://linear.app/developers/rate-limiting, https://linear.app/developers/graphql

**17. jira** - Jira Cloud issues.
- Reads: JQL search, issue, projects. Writes: create issue, comment, transition (plans).
- Auth: Basic `email:api_token` for scripts (`https://<site>.atlassian.net/rest/api/3/...`); `JIRA_URL` (`base_env`) and
  `JIRA_AUTH` (`basic`, value `email:token`).
- Limits: hourly points quota (global pool 65,000 default, a request costs 1 plus points per object returned), burst limits
  per endpoint (paid plans 100 requests a second for GET and POST, 50 for PUT and DELETE; free 25 and 12), per-issue write
  caps (20 per 2 seconds, 100 per 30 seconds). Points enforcement started 2026-03-02 for Forge, Connect and OAuth apps; API-token
  traffic stays under the burst limits only. 429 with `Retry-After` and `RateLimit-Reason`. Cost: NOT CHECKED.
- Decision: adapter. Atlassian also offers a remote MCP server (URL, auth and cost not on the page read).
- Docs read: https://developer.atlassian.com/cloud/jira/platform/rate-limiting/ and the REST v3 intro (context7)

**18. asana** - tasks.
- Reads: tasks, projects, search. Writes: create task, comment, complete (plans).
- Auth: personal access token, `Authorization: Bearer`; host `app.asana.com/api/1.0`. Key `ASANA_TOKEN`.
- Limits: 150 requests a minute on a free domain, 1,500 on a paid one; search 60 a minute; 5 concurrent duplication, instantiation
  or export jobs per user; `Retry-After` gives the wait, and rejected requests still count. Cost: NOT CHECKED.
- Decision: adapter. Docs read: https://developers.asana.com/docs/rate-limits, plus the Asana API reference through context7

**19. clickup** - tasks.
- Reads: workspaces, lists, tasks. Writes: create task, comment, status (plans).
- Auth: personal token in `Authorization: pk_...` (raw), or OAuth `Bearer`. Host `api.clickup.com/api/v2`. Key `CLICKUP_TOKEN`.
- Limits per token: 100 a minute (Free Forever, Unlimited, Business), 1,000 (Business Plus), 10,000 (Enterprise); headers
  `X-RateLimit-Limit`, `-Remaining`, `-Reset`. Cost: NOT CHECKED.
- Decision: adapter. Docs read: https://developer.clickup.com/docs/rate-limits

**20. airtable** - tables as a database.
- Reads: bases, table schema, records with a formula filter. Writes: create and update records (plans). Delete is left out.
- Auth: personal access token, `Authorization: Bearer`; host `api.airtable.com/v0`. Key `AIRTABLE_TOKEN`.
- Limits: 5 requests a second per base; 50 a second for all traffic of one user's tokens; after a 429 wait 30 seconds; Airtable
  may change the limits by plan. Cost: NOT CHECKED.
- Decision: adapter. Docs read: Airtable web API docs through context7 (airtable.com/developers/web/api)

**21. trello** - boards.
- Auth: `key` and `token` as two query parameters (`https://api.trello.com/1/...?key=&token=`). The host `query` kind carries
  one key, so this needs H6 (two names). Limits: 300 requests per 10 seconds per API key, 100 per 10 seconds per token, `/1/members/`
  100 per 900 seconds; 429 codes `API_TOKEN_LIMIT_EXCEEDED`, `API_KEY_LIMIT_EXCEEDED`. Cost: NOT CHECKED.
- Reads: boards, lists, cards. Writes: create card, comment, move card (plans).
- Decision: adapter, batch 6 after H6. Docs read: https://developer.atlassian.com/cloud/trello/guides/rest-api/rate-limits/

### CRM and support

**22. hubspot** - CRM.
- Reads: contacts, companies, deals, tickets (search). Writes: note on a record, deal stage (plans). Contact fields hold e-mail
  and phone: hidden unless `pii: true`.
- Auth: private app access token, `Authorization: Bearer`. Host `api.hubapi.com` (not on a page read; verify). Key `HUBSPOT_TOKEN`.
- Limits: private apps 100 requests per 10 seconds on Free and Starter, 190 on Professional and Enterprise (250 with the API
  Limit Increase); daily per account, shared by all private apps: 250,000, 625,000 and 1,000,000; the CRM Search API has its
  own stricter limits (numbers not on the page); headers `X-HubSpot-RateLimit-*`.
- Cost: the API comes with the plan; a paid API Limit Increase adds 1,000,000 a day per purchase (up to two).
- Decision: adapter. The official MCP server `https://mcp.hubspot.com` uses OAuth with PKCE through a connector app created in
  HubSpot, read and write (writes wait for approval), included with every seat; a headless gateway cannot do that login.
- Docs read: https://developers.hubspot.com/docs/developer-tooling/platform/usage-guidelines, https://developers.hubspot.com/mcp (the MCP URL as listed in the brief; its page was read through a search result)

**23. pipedrive** - CRM.
- Reads: deals, persons, organizations, activities. Writes: note, deal stage (plans).
- Limits: a daily token budget of 30,000 base tokens times a plan multiplier (Lite 1, Growth 2, Premium 5, Ultimate 7) times the
  seats; a call costs tokens (2 for one entity, 40 for a search); a burst window of 2 seconds per user and token (Lite 20 API-token
  requests, Ultimate 120; search 10 on all plans); 429 until midnight server time; later 403 from Cloudflare if traffic goes on.
- Auth form and base host: NOT CHECKED (the page read does not cover them). Cost: NOT CHECKED.
- Decision: adapter; read the auth page first. Docs read: https://pipedrive.readme.io/docs/core-api-concepts-rate-limiting

**24. zendesk** - support tickets.
- Reads: ticket search, ticket and comments. Writes: add an internal note; a public reply is a separate write with a plan that
  states it reaches the customer.
- Auth: API token as Basic `email/token:api_token`, base `https://<subdomain>.zendesk.com/api/v2` (inferred from the page's
  example). The page says API tokens are deprecated in favour of OAuth `Bearer` tokens: the adapter takes either in one
  variable pair (`ZENDESK_URL`, `ZENDESK_AUTH`) and the manifest notes the risk.
- Limits (requests a minute, Support API): Essential 10, Team 200, Professional 400, Enterprise 700, High Volume add-on 2,500;
  429 with `Retry-After`. Cost: NOT CHECKED.
- Decision: adapter. Docs read: https://developer.zendesk.com/api-reference/introduction/rate-limits/,
  https://developer.zendesk.com/api-reference/introduction/security-and-auth/

**25. intercom** - support conversations.
- Reads: conversations, contacts, companies, Help Center articles. Writes: internal notes, assign, close, snooze, reopen,
  create or update articles (the MCP server's own write tools).
- Auth: official MCP server `https://mcp.intercom.com/mcp` (US) or `https://mcp.eu.intercom.com/mcp` (EU), OAuth or a bearer
  token; AU workspaces are not supported. 19 tools plus 5 Fin Operator tools; only `send_operator_message` uses credits.
- REST limits: private apps 10,000 calls a minute per workspace, 25,000 across all apps (windows of 10 seconds); 429
  `rate_limit_exceeded`; headers `X-RateLimit-*`. Regional REST hosts `api.intercom.io`, `api.eu.intercom.io`, `api.au.intercom.io`
  (from the OpenAPI file in context7).
- Decision: MCP with cross-usage: bearer is accepted, the tool set is wide and mostly read-only, and writes are the narrow set
  above. Docs read: https://developers.intercom.com/docs/guides/mcp,
  https://developers.intercom.com/docs/references/rest-api/errors/rate-limiting

### Messaging and e-mail

**26. twilio** - SMS and calls.
- Reads: message list and fetch, call logs, usage. Writes: send an SMS (a plan that states the recipient count and that each
  message costs money; price NOT CHECKED).
- Auth: HTTP Basic with an API key SID and secret (recommended) or Account SID and auth token; base
  `https://api.twilio.com/2010-04-01` with resources under `/Accounts/{AccountSid}/`; form-encoded bodies. Key `TWILIO_AUTH`
  (`basic`, value `SID:secret`) and `TWILIO_ACCOUNT_SID` for the path. Limits: not on the page read.
- Decision: adapter. Docs read: https://www.twilio.com/docs/usage/requests-to-twilio

**27. resend** - transactional e-mail.
- Reads: list sent e-mails and domains. Writes: send an e-mail (plan with the recipient addresses; the privacy filter treats
  addresses like the gmail adapter does, shape checked).
- Auth: `Authorization: Bearer <API key>`, base `https://api.resend.com`, every request needs a `User-Agent` header (a request
  without one is refused with 403; the host's curl sends its own agent, to be confirmed in a test). Limit: 10 requests a second per
  team, shared by all keys. Free tier and price: NOT CHECKED. Key `RESEND_API_KEY` (name of the old row).
- Decision: adapter. Docs read: https://resend.com/docs/api-reference/introduction

**28. mailchimp** - e-mail marketing.
- Reads: audiences, campaigns, reports. Writes: add a subscriber, create a campaign draft (plans). Sending a campaign is left out.
- Auth: Basic `anystring:API key`; base `https://api.mailchimp.com/3.0` on the page read (the key's data-center suffix and
  subdomain form were not on it: NOT CHECKED), so `MAILCHIMP_URL` is a `base_env`. Limits: 10 simultaneous connections per
  user, not per key; 500 pending batch webhook events; 429 beyond. Price: NOT CHECKED.
- Decision: adapter. Docs read: https://mailchimp.com/developer/marketing/guides/quick-start/,
  the Mailchimp rate-limit guide through context7

**29. discord** - bot messages.
- Reads: channel messages, guild channels. Writes: send a message (plan).
- Auth: bot token, `Authorization: Bot <token>`: the `Bot ` prefix has a blank, which the dashboard value rule refuses, so this
  needs an `auth.prefix` option (H3). Limits: 50 requests a second per bot (per IP when there is no header); per-route limits;
  429 with `Retry-After` and `retry_after`. Base host `discord.com/api/v10`: NOT CHECKED (the page moved to docs.discord.com;
  the limit figures come from the GitHub source of the docs in context7). Cost: NOT CHECKED.
- Decision: adapter after H3. Docs read: https://github.com/discord/discord-api-docs (developers/topics/rate-limits.mdx, context7)

**30. telegram** - bot messages.
- Auth: the token is inside the URL path, `https://api.telegram.org/bot<token>/METHOD`; the page documents no header form. The
  host builds URLs from `base` and a path the script gives, and never puts a key in a path, so this needs H5.
- Limits: about 1 message a second to one chat, 20 a minute to one group, about 30 a second in free bulk broadcasts (paid up to
  1,000 a second at 0.1 Stars a message). `getUpdates` and a webhook exclude each other; updates are kept at most 24 hours.
  Cost of the API: not on the page.
- Reads: `getUpdates` (the bot's inbox). Writes: `sendMessage` (plan).
- Decision: adapter after H5. Docs read: https://core.telegram.org/bots/api (first 100,000 of 640,111 characters),
  https://core.telegram.org/bots/faq

### Hosting, CDN and devops

**31. cloudflare** - DNS and CDN.
- Reads: zones, DNS records, analytics. Writes: DNS record create and update, cache purge (plans; DNS delete left out).
- Auth: API token, `Authorization: Bearer`, base `https://api.cloudflare.com/client/v4` (seen in curl examples). Key
  `CLOUDFLARE_API_TOKEN` (the old row's name).
- Limits: 1,200 requests per 5 minutes per user across dashboard, key and token; per IP 200 a second; GraphQL 320 per 5
  minutes; after a 429 all calls are blocked for 5 minutes; `Retry-After` appears only on limited responses. Cost: NOT CHECKED.
- Decision: adapter; replaces the `cloudflare` raw row. Docs read: https://developers.cloudflare.com/fundamentals/api/reference/limits/

**32. vercel** - deployments.
- Reads: projects, deployments, domains. Writes: redeploy (plan). Environment variables are left out (secrets).
- Auth: `Authorization: Bearer <access token>`, base `https://api.vercel.com`, `?teamId=` for another team; headers
  `X-RateLimit-Limit`, `-Remaining`, `-Reset`; figures NOT CHECKED. Key `VERCEL_TOKEN` (name of the `vercel_api` row). Cost:
  NOT CHECKED. Whether Vercel runs an official MCP server: NOT CHECKED.
- Decision: adapter, id `vercel` collides with the AI gateway row; use the id `vercelapp` or remove the row. Default: id
  `vercelapp`, nothing removed (the gateway row is a model provider and stays). Docs read: https://vercel.com/docs/rest-api

**33. sentry** - errors.
- Reads: issues of a project, one issue and its latest event, releases. Writes: resolve an issue (plan).
- Limits: per caller and endpoint, requests a second plus concurrent requests; headers `X-Sentry-Rate-Limit-Limit`,
  `-Remaining`, `-Reset`; limits are tied to the caller, not the token. Token kinds, base host and region hosts: NOT CHECKED
  (the old row uses `https://sentry.io/api/0` with `SENTRY_AUTH_TOKEN`). Cost: NOT CHECKED.
- Decision: adapter on that row's key; the official MCP server `https://mcp.sentry.dev/mcp` signs in with OAuth. Docs read:
  https://docs.sentry.io/api/ratelimits/, https://mcp.sentry.dev/

**34. supabase** - database and storage.
- Official MCP server `https://mcp.supabase.com/mcp`: browser OAuth by default; a personal access token in an `Authorization`
  header for CI. URL options: `?read_only=true` (SQL runs as a read-only Postgres user), `?project_ref=<id>` (one project,
  account tools off), `?features=database,docs` (tool groups; storage is off by default). `create_project` and `create_branch`
  show a cost confirmation. The page warns about prompt injection from stored data.
- Decision: MCP with cross-usage, always with `read_only=true` and a `project_ref`. Docs read:
  https://supabase.com/docs/guides/getting-started/mcp

### Analytics

**35. posthog** - product analytics.
- Reads: HogQL `query`, insights, events, feature flags. Writes: none.
- Auth: personal API key (also project secret keys in beta, service accounts, OAuth), hosts `us.posthog.com` or `eu.posthog.com`
  for the private API (ingestion hosts are separate). Keys `POSTHOG_API_KEY`, `POSTHOG_URL` (`base_env`).
- Limits per personal key: analytics endpoints 240 a minute and 1,200 an hour; `events/values` 60 and 300; `query` 2,400 an hour;
  other CRUD 480 a minute and 4,800 an hour. Price of the cloud plans: NOT CHECKED. A PostHog MCP server exists (referenced on the
  page; not read).
- Decision: adapter. Docs read: https://posthog.com/docs/api

**36. plausible** - site analytics.
- Reads: `POST /api/v2/query` (a read), list of sites. Writes: none (the Sites API key that can change sites is not used).
- Auth: Stats API key as `Authorization: Bearer`, scoped to one team; host `plausible.io` (self-hosting not covered on the
  page). Key `PLAUSIBLE_API_KEY`.
- Limit: Business plans share 600 requests an hour per team across all keys and MCP calls; 429 beyond. Terms: the Stats API is
  a Business plan feature, with a 30-day free trial without a card.
- Decision: adapter; `/api/v2/query` goes in `read_post`. Docs read: https://plausible.io/docs/stats-api

### Storage and booking

**37. dropbox** - files.
- Docs page rendered only site navigation. Hosts, auth, limits and cost: NOT CHECKED. Read the HTTP docs through a browser tool
  before the batch. Short-lived tokens with a refresh token would fit the existing `oauth` kind; that is a guess to verify.

**38. calendly** - booking.
- Official scheduling MCP endpoint `https://mcp.calendly.com`; the page read states nothing about its auth, and the REST
  host, token type, plans and limits were not on it (NOT CHECKED). Decision: MCP with cross-usage if it accepts a bearer token,
  else an adapter. Docs read: https://developer.calendly.com/getting-started

## 3a. Shopify in depth

### API and version

- The Admin API is GraphQL. The REST Admin API is legacy and not covered here. Endpoint
  `https://{store}.myshopify.com/admin/api/{version}/graphql.json`, `POST`, header `X-Shopify-Access-Token`
  (https://shopify.dev/docs/api/admin-graphql/latest).
- Version scheme: a new version every three months at 5 pm UTC on the first day of the quarter, named `YYYY-MM`; a stable version
  is supported at least 12 months, with at least nine months of overlap; a request to a version that is no longer served falls
  forward to the oldest accessible stable one (https://shopify.dev/docs/api/usage/versioning).
- On 2026-12-24 the page lists: `2025-04`, `2025-07`, `2025-10` unsupported; `2026-01` stable until 2027-01-16; `2026-04` until
  2027-04-16; `2026-07` until 2027-07-16; **`2026-10` the latest stable**, accessible until 2027-10-16; `2027-01` a release
  candidate (due 2027-01-01).
- The adapter pins `2026-10` in one constant (`API_VERSION`) and `adapters.shopify.info()` prints it. A change of version is one
  edit plus a re-run of the fake tests; the unversioned alias is not used (it would change under the tests).

### Auth for one store

The user's case is a custom app of the user's own store. Two kinds exist and the docs now separate them:

1. Legacy custom app made in the store admin (Settings, Apps and sales channels, Develop apps): an Admin API access token
   shown once ("Reveal token once"), which does not expire. "You can no longer create new admin-created custom apps"; existing
   ones keep their token. Header `X-Shopify-Access-Token`. Fits the host today with `auth.t` = `header`.
   (https://shopify.dev/docs/apps/build/authentication-authorization/access-tokens/generate-app-access-tokens-admin; a search
   result quotes the cut-off as 2026-01-01, a forum post, not read on the docs.)
2. Dev Dashboard app with the client-credentials grant: `POST https://{shop}.myshopify.com/admin/oauth/access_token` with
   `client_id`, `client_secret`, `grant_type=client_credentials` (parameters from a search result of the docs; the content type
   was not read); the reply has `access_token`, `scope` (the scopes the store granted) and `expires_in` always 86399, so the
   token lives 24 hours and is renewed by the same call. Only for a store in the same organization as the app; the app must be
   installed (else `app_not_installed`); other stores fail with `shop_not_permitted`. Do not send a `scope` parameter. The
   client id is the one on the app's Settings page, not the numeric app id.
   (https://shopify.dev/docs/apps/build/authentication-authorization/access-tokens/client-credentials-grant)

Manifest (target; kind 2 needs H1, and the `header` option of H1 because `oauth` sends `Bearer` today):

```json
{ "id": "shopify", "kind": "shop", "base_env": "SHOPIFY_STORE_URL",
  "auth": { "t": "header", "env": "SHOPIFY_ADMIN_TOKEN", "name": "X-Shopify-Access-Token" },
  "guard": true, "hosts": ["$SHOPIFY_STORE_URL"], "shared": ["privacy.ts", "svc.ts", "gql.ts"],
  "writes": ["update", "stock", "note"], "license": { "spdx": "MIT", "api_terms": "https://www.shopify.com/legal/api-terms" } }
```

`api_terms` URL is the usual one but was not fetched: NOT CHECKED. After H1 the `auth` object becomes
`{ "t": "oauth", "grant": "client_credentials", "access_env": "SHOPIFY_ADMIN_TOKEN", "client_id_env": "SHOPIFY_CLIENT_ID",
"client_secret_env": "SHOPIFY_CLIENT_SECRET", "token_path": "/admin/oauth/access_token", "header": "X-Shopify-Access-Token" }`:
a ready token in `SHOPIFY_ADMIN_TOKEN` wins (as `GOOGLE_ACCESS_TOKEN` does for Google), else the host mints one and keeps it in
memory until 60 seconds before expiry.

Key names (none exists in `keys.rs`; they become settable by the manifest alone): `SHOPIFY_STORE_URL` (the full address
`https://<store>.myshopify.com`, no path, no query; `base_env` rule), `SHOPIFY_ADMIN_TOKEN`, and after H1 `SHOPIFY_CLIENT_ID`,
`SHOPIFY_CLIENT_SECRET`. The names are the usual ones and pass `name_ok`. Hardening idea, not required: a `host_suffix` check
so that `SHOPIFY_STORE_URL` must end in `.myshopify.com` (the host variable is the user's own config, so this is a guard against a
typo, not against an attack).

### Scopes (https://shopify.dev/docs/api/usage/access-scopes)

| Resource | Read | Write |
|---|---|---|
| Products, variants, collections | `read_products` | `write_products` |
| Orders, fulfillments, transactions | `read_orders` | `write_orders` |
| Inventory items and levels | `read_inventory` | `write_inventory` |
| Customers, segments | `read_customers` | `write_customers` (not used) |
| Locations | `read_locations` | none |

- `read_orders` and `write_orders` cover orders of the last 60 days. Older orders need `read_all_orders` next to one of them;
  it grants nothing alone. An app created under a merchant organization in the Dev Dashboard needs no Shopify approval for
  it; one under a Partner organization must ask first.
- "By default, apps don't have access to any protected customer data." The page does not say which scopes count as protected
  and says the API returns no protected data from non-development stores before approval. Whether an app on the owner's own
  store is exempt was not read: NOT CHECKED, to be tested with one real call before the customer reads are promised.
- Scopes needed per adapter operation are printed in the error text of a 403 (`httpFail` hint `scope`).

### Operations, first wave

All calls are fixed GraphQL documents inside the adapter; the script supplies only arguments, never GraphQL text (so there is
no injection and the cost of each document is known). Reads answer as tab-separated lines, capped at 12,000 bytes with the
`[cut: ...]` footer (the cap of `svc.ts` is 8,000 by default and `max` raises it to 100,000; this adapter sets the default to
12,000 as the standard says).

| Call | Does | Scope | Plan |
|---|---|---|---|
| `info()` | shop name, plan, currency, API version in use | none | no |
| `products({query, limit, after})` | id, title, status, vendor, total inventory, price range, updated | `read_products` | no |
| `product(id)` | variants (id, sku, price, inventory item id), tags, description cut to 1,000 characters | `read_products` | no |
| `orders({query, limit, after})` | name, created, financial and fulfillment status, total, currency, line count, customer display name | `read_orders` | no |
| `order(id)` | line items, shipping status, note, tags | `read_orders` | no |
| `inventory({sku \| item, location})` | `available` and `on_hand` per location | `read_inventory`, `read_locations` | no |
| `customers({query, limit})` | id, display name, order count, amount spent, tags; no e-mail, phone or address | `read_customers` | no |
| `locations()` | id, name, active | `read_locations` | no |
| `query(gql, vars)` | an escape hatch for reads: refuses a document whose operation is not `query` (comments stripped, then the first keyword is checked) | by document | no |
| `update({id, title, descriptionHtml, status, tags})` | `productUpdate(product: ...)`; does not touch variants or prices (the docs: `productUpdate` "doesn't support updating product variants"; those use `productVariantsBulkUpdate`, left for the second wave) | `write_products` | yes, `writes: update` |
| `stock({item, location, quantity, expect})` | `inventorySetQuantities` with `name: "available"`, `reason: "correction"` | `write_inventory` | yes, `writes: stock` |
| `note({order, text})` | `orderUpdate` with `note`; the docs say `note` overwrites, so the adapter reads the old note and sends old plus the new line; the plan shows both | `write_orders` | yes, `writes: note` |

Details taken from the docs and kept in the tests:
- `stock`: the page says use `inventorySetQuantities` only when this system is the source of truth, else `inventoryAdjustQuantities`;
  always pass the expected current quantity. From `2026-07` each quantity entry carries `changeFromQuantity` (required; `null`
  skips the check) and an idempotency key through `@idempotent(key: ...)` is required (optional from `2026-01`). The adapter
  reads the current quantity, sends it as `changeFromQuantity`, and generates the idempotency key; a `CHANGE_FROM_QUANTITY_STALE`
  error is shown as "the stock changed since the plan; run the plan again". `expect` lets the caller state the number it saw.
- Mutations answer HTTP 200 with `userErrors`; a non-empty list is thrown as one line.
- Left for the second wave: variants and prices, fulfillment, refunds, order cancel, customer writes, deletes, collections,
  metafields, bulk operations. None of them is reachable: `query` refuses mutations and the three writes are fixed documents.
- Personal data: customer name only by default; `pii: true` adds e-mail, phone and address on `orders`, `order` and
  `customers`. The privacy filter on outgoing text stays: an e-mail address cannot be a search text, so a customer cannot be
  searched by address (the same limit as `gmail.search`). Searching by id, name or tag works.

### Cost, rate limit, pagination

- Rate limit is calculated query cost in points (https://shopify.dev/docs/apps/build/apis/graphql-admin/rate-limits): Standard
  100 points a second with a 2,000-point bucket, Advanced 200 and 4,000, Shopify Plus 1,000 and 20,000, enterprise (Commerce
  Components) 2,000 and 40,000. One query may not exceed 1,000 points on any plan. The response carries
  `extensions.cost` with `requestedQueryCost`, `actualQueryCost` and `throttleStatus` (`maximumAvailable`, `currentlyAvailable`,
  `restoreRate`). A query over the single maximum answers 200 with `extensions.code: "MAX_COST_EXCEEDED"`, `cost`, `maxCost`.
  The `THROTTLED` code shape and the REST-style headers were not on the pages read: NOT CHECKED, to be seen on the fake only
  until a live run.
- Adapter rule: default `first` 25, at most 250; the document's cost stays far below 1,000. On a throttle it waits
  `(requested - currentlyAvailable) / restoreRate` seconds once if that is 5 seconds or less, else it throws "rate limited: wait
  N s". On `MAX_COST_EXCEEDED` it says "narrow the query or lower limit". The cost line (`cost 12/2000`) is printed in `info()` only.
- The `limits` page adds: arrays of inputs accept at most 250 items; pagination reaches at most 25,000 objects per array, and
  count queries are exact up to 25,000 (then 25,001); a store with 500,000 variants may create at most 10,000 new variants a
  day (not Plus); with 50,000 variants at most 1,000 variants may be updated a day.
  (https://shopify.dev/docs/api/usage/limits)
- Pagination (https://shopify.dev/docs/api/usage/pagination-graphql): at most 250 per request, `first` and `after` (the
  `endCursor` of `pageInfo`), `nodes` preferred over `edges`. The adapter returns one page and a last line `next: after=<cursor>`
  when `hasNextPage` is true; it never loops by itself. For more than 25,000 objects Shopify points to bulk operations (not in the first wave).
- Order queries take the Shopify search syntax in `query` (`financial_status:authorized`, `fulfillment_status:unfulfilled`,
  `updated_at:>2026-05-01`); `sortKey` defaults to `PROCESSED_AT`.

### Webhooks

Not needed: the adapter polls on demand. Nothing listens.

### The guard problem and H2

Reads and writes go to one `POST` path. With `read_post` listing that path the host lets a mutation through without `confirm`;
without it every read needs `confirm: true`, which defeats the plan model. H2 (section 5) adds a body rule to `read_post`
(`{ "path": "...", "body_deny": "\\bmutation\\b" }`), so the host itself refuses a mutation without `confirm`, as it does for
`hetzner.create`. Until H2 exists the adapter must be built with the check in its own code only, and the manifest note says so.

### Test plan (fake server, like the other adapters)

Files: `shopify/adapter.test.ts`, a `shopify` handler in `test/fake.ts` that answers by the operation name found in the posted
`query`, fixtures inline. Tests, each one starts the fake and calls `useFake(f, { SHOPIFY_ADMIN_TOKEN: KEY("shopify") },
{ SHOPIFY_STORE_URL: f.url })`:

1. `info` and a read: path is `/admin/api/2026-10/graphql.json`, method POST, header `X-Shopify-Access-Token` equals the fake key,
   body has `query` and `variables`; `writesOf("shopify")` equals `["update","stock","note"]`.
2. `products`, `orders`, `customers`: output is a tab table; with no `pii` the fake's e-mail string is absent from the output
   (assert), with `pii: true` it is present; `limit` over 250 throws; default is 25.
3. Pagination: the fake returns `hasNextPage: true` and an `endCursor`; the last line is `next: after=<cursor>`; passing it
   sends `after`.
4. `query()` refuses `mutation`, `subscription`, a comment hiding the keyword, and accepts a named query.
5. Cap: a fake with 400 products makes an answer over 12,000 bytes; the output ends with `[cut: N of M bytes ...]`.
6. Throttle: fake answers `THROTTLED` with `throttleStatus`; the adapter waits and retries once (fake clock or a 0.01 s restore);
   a second throttle throws "rate limited: wait". `MAX_COST_EXCEEDED` gives the "narrow" message.
7. Writes are plans: `update`, `stock`, `note` without `confirm` return a plan and `f.sent("shopify")` has no mutation
   (`test/conform.ts`); with `confirm: true` exactly one mutation is sent. `stock` sends `changeFromQuantity` and an `@idempotent`
   directive; `CHANGE_FROM_QUANTITY_STALE` becomes the short message. `note` sends old note plus new text. A non-empty
   `userErrors` throws one line.
8. Errors: 401 says to set `SHOPIFY_ADMIN_TOKEN`; 403 names the scope; 429 and 5xx short; a missing store URL says to set
   `SHOPIFY_STORE_URL`; a token never appears in any output or error (`scrub`).
9. Privacy: a note or title that looks like a secret, a local path or an e-mail address is refused before anything is sent.
10. Manifest tests that already exist cover `hosts` including `$SHOPIFY_STORE_URL`, `guard`, write names, `base_env`.
11. After H2: a host-level test in `src/omni.rs` that a mutation body without `confirm` is refused while a query body passes.
12. A live run with a real token is not part of the tests (no key is available); the README row says "tested on a fake only"
    like the other account adapters.

Size estimate from `slack` (76 lines code, 106 test) and `gcal` (71, 109): `shopify/adapter.ts` about 130 lines (twelve
calls, two helpers), `adapter.test.ts` about 140, `adapter.json` 22, `gql.ts` about 50 shared.

## 4. Build plan

Two agents at most at one time. Sizes are lines of `adapter.ts` + `adapter.test.ts` + `adapter.json`, estimated from the
existing adapters (slack 76 + 106 + 26, gcal 71 + 109 + 28, notion 30 + 44 + 25, hetzner 49 + 39); a read-only REST adapter is
about 150 lines in all, one with three writes about 220. Each adapter also adds one `mod.ts` line, one `ad!("<id>")` line
in `src/adapters.rs`, one handler in `test/fake.ts` and one README row, and updates the counts in `omniapi/test/e2e.ts`; the
`new-adapter` snippet makes the folder (it makes a `header` key read-only skeleton; `basic`, `base_env`, `read_post`, `writes`
and `shared` are added by hand).

Shared code, and why it is not duplicated:

| Piece | Where | Used by | Size |
|---|---|---|---|
| `gql.ts`: one GraphQL POST (`{query, variables}`), 200 with `errors` turned into one line, cost and throttle reading, query-only check | `adapters/gql.ts` next to `svc.ts`, listed in `shared` | shopify, linear (a third GraphQL service would reuse it; Railway's row is GraphQL too) | about 50 |
| `svc.ts`, `privacy.ts` (exist) | `adapters/` | every new adapter | 0 |
| `form.ts` or none: BaseLinker alone sends `method` and JSON `parameters` as a form; kept inside `baselinker/adapter.ts` until a second user exists | in the adapter | baselinker | 0 |
| Host changes H1 to H6 | `src/omni.rs`, `src/adapters.rs`, `adapters/test/direct.ts` (the test transport mirrors the host), `src/keys.rs` unchanged | many | section 5 |

Rule: a helper moves to a shared file only at its second user, as `deepwiki`'s MCP client waits for a second MCP adapter.

| Batch | Agent | Adapters | Lines (est.) | Needs | Order reason |
|---|---|---|---|---|---|
| H | A (Rust) | host changes H1, H2, H3 first; H4, H5, H6 later | 200 Rust + 80 TS test mirror + 8 Rust tests | none | Unblocks batch 2, 6, 7. Start now, parallel to batch 1. |
| 1 | B | woocommerce, fakturownia, inpost, square | 4 x 160 = 640 | none | Shop and money services with a static token; nothing waits on the host. |
| 2 | B, after H1 and H2 | shopify, baselinker, paypal, xero, linear (+ `gql.ts`) | 220 + 200 + 170 + 180 + 160 + 50 = 980 | H1, H2 | The named wish first; fakes for its token flow. Linear rides along because `gql.ts` has two users then. |
| 3 | A or B | jira, asana, clickup, airtable, hubspot | 5 x 160 = 800 | none | Project and CRM tools, static tokens. |
| 4 | next free | pipedrive (read its auth page first), zendesk, twilio, resend, mailchimp | 5 x 160 = 800 | none | Support and messaging. Resend replaces its old row. |
| 5 | next free | cloudflare, vercelapp, sentry, posthog, plausible | 5 x 160 = 800 | none | Devops and analytics; cloudflare and sentry replace old rows. |
| 6 | next free | discord (H3), telegram (H5), trello (H6), wise, p24 and dropbox after their docs are read | 6 x 160 = 960 | H3, H5, H6 | Small host changes each. |
| 7 | next free | allegro, quickbooks, etsy, ebay | 4 x 200 = 800 | H1, H4 | The rotating-refresh-token store is the largest host change; only if the user wants these. |
| MCP | the user or a config agent | stripe, intercom, supabase, calendly as `servers.toml` entries | 0 lines of code | per server | Config only; the live `servers.toml` is the user's file. |

Total about 5,800 lines of new TypeScript and JSON for 34 adapters (about 170 each) plus 300 lines of host code. Existing 26
adapters took 2,318 lines of `adapter.ts` including shared files, so this is the same order of work, in seven agent runs.

Per adapter definition of done, copied from the adapter standard: manifest complete (`hosts`, `guard`, `writes`, `license` with
`api_terms`), read-only by default, writes are plans without `confirm: true`, answers capped at 12,000 bytes with the cut footer,
the `privacy.ts` filter on everything that leaves, the test written first and seen failing, the README row with one real call and
its output (a fake output until a key exists, and marked so), `adapters.list()` shows it, `cargo test -p codemode` and the e2e counts pass.

## 5. Host changes

| # | Change | Where | Size | Why |
|---|---|---|---|---|
| H1 | `oauth` row options: `grant: "client_credentials"` (no refresh token needed), `client_auth: "basic"` (client id and secret in the `Authorization: Basic` header, not in the body), `header: "<name>"` (send the token raw in that header instead of `Authorization: Bearer`), `token_path` (token URL relative to `base_env` for per-store hosts); the manifest check and `direct.ts` mirror them | `src/omni.rs` `bearer()`, `src/adapters.rs` validation, `adapters/test/direct.ts` | 70 to 100 Rust lines, 4 tests | PayPal, Xero, eBay, Allegro, QuickBooks use Basic client auth; PayPal, Xero, Shopify Dev Dashboard use client credentials; Shopify wants its own header. |
| H2 | `read_post` entries may be objects `{ "path": "...", "body_deny": "<regex>" }` (and `body_allow` for BaseLinker: `method=get`); the host checks the request body before it lets a POST pass without `confirm` | `src/omni.rs` `read_post` and its call at line 424 | 25 lines, 3 tests | One path serves reads and writes for GraphQL (Shopify, Linear) and BaseLinker. |
| H3 | `auth.prefix` for `header` and `bearer` (a literal prefix such as `Bot `) | `src/omni.rs` | 6 lines, 1 test | Discord's `Bot ` prefix has a blank that a stored value may not have. |
| H4 | The host stores a rotated refresh token: after a refresh the new value is written to `keys/keys.env` of the state dir (`keys::set_in`, atomic, 0600) and read back first; a failed write keeps it in memory and the answer says so | `src/omni.rs` `bearer()`, `src/keys.rs` | 80 to 120 lines, 5 tests | Allegro, QuickBooks, Xero (authorization code), probably Etsy. Risk: a lost new token ends the session; the old one has a grace of 60 seconds (Allegro) or 30 minutes (Xero). |
| H5 | `auth.t = "path"`: the key replaces `{key}` in the base URL (`https://api.telegram.org/bot{key}`), is scrubbed from answers and errors | `src/omni.rs` `base_of` | 25 lines, 2 tests | Telegram. |
| H6 | `query` auth with two variables (`env` and `env2`, names `key_name`, `token_name`) | `src/omni.rs`, `src/adapters.rs`, `direct.ts` | 15 lines, 1 test | Trello. |

`keys.rs` needs no change for any of these: new names come from the manifests.

## 6. Open questions

1. Shopify token: is there a legacy custom app token (made before the 2026 cut-off)? Default: build for the static token
   (`SHOPIFY_ADMIN_TOKEN`) in batch 2 and add the client-credentials path with H1 in the same batch, because a new app cannot
   get a static token.
2. May an agent change `src/omni.rs` for H1, H2 and H3 now (about 100 lines of Rust with tests)? Default: yes, as batch H on
   one agent, in parallel with batch 1. H4 to H6 wait for batch 6 and 7.
3. Order of the Polish services against the global ones? Default: as ranked (Shopify, then BaseLinker, WooCommerce, InPost,
   Fakturownia, then PayPal and Xero); Allegro and QuickBooks late because of H4.
4. Customer data (name, e-mail, phone, address) in answers: hidden unless a call says `pii: true`. Default: hidden, as written
   in section 3a; say so if the shop reads should return names and e-mails by default.
5. Stripe, Intercom, Supabase and Calendly as MCP servers by cross-usage: who adds the entries to the live `servers.toml`
   (with `read_only=true` and a `project_ref` for Supabase)? Default: the user adds them; this design lists the URLs and the
   auth form; OAuth-only servers (HubSpot, Sentry, Square, Linear, Atlassian) stay adapters with static tokens, because
   whether the gateway can hold a browser OAuth login for a remote MCP server was not checked.
