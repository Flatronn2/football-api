# Football API

Rust ile yazılmış, Cloudflare Workers üzerinde çalışan bir futbol veri servisi. REST ile fikstür, maç detayı, kadro, orta hakem, olaylar ve istatistikler alınır. WebSocket ile canlı skorlar ve seçilen maçın değişiklikleri izlenir.

[Uygulama entegrasyonu](docs/entegrasyon.md) · [Node.js istemcisi](examples/football.mjs) · [REST sözleşmesi](openapi.json) · [Kurulum ve işletim](README.me) · [MIT lisansı](LICENSE)

## Nereden başlamalıyım?

| Amacım | İlk adım |
|---|---|
| Mevcut servisi uygulamama bağlamak | Servis yöneticisinden kök adres ve uygulama tokeni alın. [Entegrasyon kılavuzunu](docs/entegrasyon.md) izleyin. |
| Kendi Worker'ımı kurmak | Aşağıdaki yerel kurulumla başlayın. Kendi yetkili SportsAPI Pro hesabınızı kullanın. |
| API üzerinde çalışmak | Yollar ve veri dönüşümleri [lib.rs](src/lib.rs), bağlantı yönetimi [edge.rs](src/edge.rs) içindedir. |

Bu depo kodu paylaşır. Üretim adresi, hesap, erişim anahtarı veya veri dağıtım hakkı sağlamaz. Maç yanıtları kalıcı olarak saklanmaz. Uygulamanın sunucusu tek bir servis tokeni kullanır. Kullanıcı oturumlarını ve istek sınırlarını uygulama yönetir.

## Yerel kurulum

Node.js 22.19 veya üzeri, npm, Rust stable ve rustup gerekir. Proje kökünde çalıştırın.

```sh
rustup target add wasm32-unknown-unknown
cargo install worker-build --version 0.9.0 --locked
npm ci
npm run setup:local
```

Oluşan `.dev.vars` içinde `SPORTS_API_KEY` değerini doldurun. `APP_TOKEN` boşsa kurulum komutu rastgele bir değer oluşturur. Gizli dosyayı Git'e eklemeyin. İlk terminalde `npm run dev` komutunu çalıştırın. İkinci terminalde aşağıdaki örneği deneyin. Wrangler farklı bir port gösterirse adresi değiştirin.

```sh
curl -fsS http://127.0.0.1:8787/health
FOOTBALL_ORIGIN=http://127.0.0.1:8787 node --env-file=.dev.vars examples/football.mjs
```

İlk çağrı `{"status":"ok"}` döndürür. İkinci komut bir gerçek REST isteği yapar, varsa maç numarası gösterir ve genel WebSocket akışını yaklaşık 30 saniye dinler. Tek maç denemesi için komutun sonuna güncel bir maç numarası ekleyin.

## REST yolları

Tüm istekler GET kullanır. `/health` dışındaki yollar `Authorization: Bearer <APP_TOKEN>` başlığını gerektirir. Aynı başlık WebSocket bağlantısı açılırken de gönderilir. Gerçek tokeni yalnızca güvenilir sunucuda saklayın.

| Yol | İçerik |
|---|---|
| `/health` | Worker sağlık kontrolü |
| `/v1/matches?date=YYYY-MM-DD&page=1` | UTC fikstürü ve varsa sayfalama |
| `/v1/matches/live` | Canlı maçlar |
| `/v1/matches/{id}` | Maç özeti, takımlar, skor, durum, varsa stat ve lig |
| `/v1/matches/{id}/lineups` | Kadrolar, dizilişler, yedekler, onay durumu |
| `/v1/matches/{id}/players` | Oyuncu bazında mevcut istatistikler |
| `/v1/matches/{id}/events` | Gol, kart, oyuncu değişikliği ve mevcut VAR olayları |
| `/v1/matches/{id}/statistics` | Dönemlere göre takım istatistikleri |
| `/v1/matches/{id}/referees` | Varsa orta hakem |

Başarılı veri yanıtında `data` alanı vardır. Fikstür ayrıca `pagination` içerebilir. Örneğin `{"error":"source_quota"}` yanıtında HTTP 429 döner. [Hata tablosu ve veri alanları](docs/entegrasyon.md) uygulama davranışını ayrıntılandırır.

## WebSocket

| Bağlantı yolu | Abonelikler |
|---|---|
| `/v1/live` | `live-scores` |
| `/v1/live/{id}` | `match:{id}`, `match:{id}:incidents`, `match:{id}:lineups`, `match:{id}:stats` |

Kanallar bağlantı yolundan seçilir. İstemci yalnızca düz metin `ping` gönderebilir. `pong` dışındaki sunucu mesajları JSON biçimindedir. Kısmi skor mesajına örnek olarak aşağıdaki kurgu verilebilir.

```json
{"type":"update","channel":"match:42","data":{"eventId":42,"homeScore.current":2}}
```

Ev sahibi skorunu 2 yapın ve deplasman skorunu koruyun. Geç bağlananlar için geçmiş mesajlar saklanmaz. Başlangıç durumunu ve yeniden bağlantı sonrası eksik verileri REST ile tamamlayın. [Çalışan örnekte](examples/football.mjs) bağlantı yenileme ve skor birleştirme kodu bulunur.

## İşleyiş ve sınırlar

- Uygulama sunucusu Worker'a bağlanır. Worker, `MatchHub` Durable Object üzerinden sağlayıcıya ulaşır. Son izleyici ayrılınca kaynak WebSocket kapanır.
- Yalnızca aynı anda devam eden özdeş REST istekleri birleştirilir. Tamamlanan yanıtlar saklanmaz. Aktif abonelikler ve devam eden istekler bellektedir.
- Sağlayıcı kotası tüm kullanıcılar arasında paylaşılır. Aynı ekran için sürekli REST sorgusu göndermeyin. [Kaynak kotalarını](https://www.sportsapipro.com/docs/rate-limits) ve [Cloudflare kullanım sınırlarını](https://developers.cloudflare.com/durable-objects/platform/pricing/) ayrı izleyin.
- Geliştirme yapılandırmasında `workers.dev` ve önizleme adresleri kapalıdır. [Dağıtım adımlarını](README.me) izleyin. Depoya push yapmak Worker'ı otomatik yayınlamaz.

## Test

```sh
npm test
npm run build
npm run test:worker
npx wrangler deploy --dry-run --outdir dist
```

Bu komutlar canlı maç sorgusu yapmaz. GitHub Actions sentetik verilerle test çalıştırır. [Ayrıntılı belgede](README.me) gerçek sağlayıcı bağlantı testleri ve kota etkileri açıklanmıştır.

## Lisans ve veriler

[MIT lisansı](LICENSE) kaynak kodunu kapsar. [SportsAPI Pro koşulları](https://www.sportsapipro.com/terms) veri kullanımına ayrıca uygulanır. Yetkili uygulamanızda kullanıcıya gösterim ile bağımsız veri dağıtımını ayırın. Anahtar paylaşmayın, ham veriyi herkese açmayın ve servisi genel veri dağıtım noktası olarak kullanmayın.
