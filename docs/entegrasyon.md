# Football API | Uygulama entegrasyonu

## İlk bağlantı

Bu belgede `api.example.com` yer tutucudur. Servis yöneticisinin verdiği adresi kullan. [Örnek istemciyi](../examples/football.mjs) ve [ayar şablonunu](../examples/.env.example) aynı klasöre indir.

Bu kılavuz, maç listesini ve canlı maç ekranını uygulamanın kendi sunucusuna bağlamak içindir. REST ile ilk durumu al, WebSocket ile değişen alanları güncelle. Örnek istemci Node.js kullanır. Aynı HTTP başlıkları ve mesaj biçimleri diğer sunucu dillerinde de geçerlidir.

### Verinin izlediği yol

1. Mobil uygulama veya tarayıcı, kullanıcının oturumuyla kendi sunucuna bağlanır.
2. Sunucun oturumu ve istek sınırını kontrol eder. Football API'ye yalnızca sunucuda saklanan `APP_TOKEN` ile bağlanır.
3. Worker maç verisini alır. Sunucun ilgili ekranın ihtiyaç duyduğu alanları yetkili izleyicilere iletir. Her kullanıcı için yeni bir kaynak bağlantısı açma.

### Sunucu ayarları

```dotenv
FOOTBALL_ORIGIN=https://api.example.com
APP_TOKEN=
```

`APP_TOKEN` değerini servis yöneticisinden güvenli bir kanalla al. Canlıda sunucunun gizli değişken yönetimine kaydet. Sağlayıcının `SPORTS_API_KEY` anahtarı yalnızca Worker'da kalır. Tokeni URL'ye, mobil pakete, tarayıcı koduna, ekran görüntüsüne veya günlüklere koyma.

### İlk kontrol

```sh
curl -fsS https://api.example.com/health
```

Beklenen yanıt `{"status":"ok"}`. Bu kontrol sağlayıcı kotası harcamaz. Ardından sunucudan `GET /v1/matches/live` çağrısını yap. Erişim başlığı tüm veri isteklerinde ve WebSocket açılışında aynıdır.

```http
Authorization: Bearer <APP_TOKEN>
```

`<APP_TOKEN>` yerine gerçek değeri yerleştir. Küçüktür ve büyüktür işaretlerini gönderme. Başlık yoksa 401 beklenir. Kullanıcının tarayıcısında bu adresi açmak, yetkili bir sunucu isteğinin yerini tutmaz.

## Hangi ekran hangi veriyi ister?

Bütün yollar kök adrese eklenir. HTTP yöntemi `GET`. Başarılı yanıtta veriler `data` içindedir. Yalnızca fikstür yolunda sorgu parametreleri kabul edilir.

| Ekran | İstek yolu | data |
|---|---|---|
| Günün maçları | `/v1/matches?date=2026-12-18&page=1` | Dizi |
| Şu an oynananlar | `/v1/matches/live` | Dizi |
| Maç başlığı | `/v1/matches/{id}` | Nesne |
| İlk 11 ve yedekler | `/v1/matches/{id}/lineups` | Nesne |
| Oyuncu performansı | `/v1/matches/{id}/players` | Nesne |
| Takım istatistikleri | `/v1/matches/{id}/statistics` | Dizi |
| Olay akışı | `/v1/matches/{id}/events` | Dizi |
| Orta hakem | `/v1/matches/{id}/referees` | Nesne |

### Maç numarasını bul

Fikstür veya canlı maç dizisinden seçilen satırın `id` alanını al. Örneğin `id = 42` için `/v1/matches/42` kullan. Kimlik 1 ile 15 basamak arasındadır ve sıfırla başlayamaz. Buradaki 42 örnek değerdir. Takım ya da lig numarasını kullanma.

### Tarih ve sayfa

`date` zorunludur ve UTC takviminde YYYY-MM-DD biçimindedir. `page` isteğe bağlıdır. 1 ile 9999 arasında olmalıdır. Yanıtta `pagination` varsa `page < totalPages` olduğu sürece sonraki sayfa istenebilir. Sayfalama yoksa kendiliğinden yeni istek üretme.

Yerel güne göre liste yaparken zaman diliminin UTC sınırını hesaba kat. Örneğin İstanbul'da 00.30'da başlayan maç, önceki UTC gününe ait olabilir. Gerekirse iki takvim gününü al, `id` ile tekilleştir ve yerel tarihe göre süz.

### İstekleri ekrana göre seç

Liste kartları için toplu yanıt yeterlidir. Her kart için ayrı detay çağrısı yapma. Detay açıldığında özeti yükle. Oyuncu istatistikleri ve hakem gibi ek alanları yalnızca ilgili sekme açıldığında iste.

Örnek istemciyi kurduktan sonra bir ES modülünde şu iki çağrıyı deneyebilirsin. Maç varsa toplam iki REST isteği yapılır.

```js
import { live, match } from "./football.mjs";
const { data: games } = await live();
if (games[0]?.id) {
  const { data: squad } = await match(games[0].id, "lineups");
  console.log(squad.confirmed, squad.home?.players?.length);
}
```

## Yanıtı ekrana dönüştürme

### Skor kartı

Aşağıdaki örnekler kurgusaldır. Alanların bir kısmı maçın durumuna ve kapsama göre eksik gelebilir.

```json
{
  "data": {
    "id": 42, "status": {"description": "HT"},
    "homeTeam": {"name": "Kuzey"}, "awayTeam": {"name": "Güney"},
    "homeScore": {"current": 1}, "awayScore": {"current": 0}
  }
}
```

Takım adlarını `homeTeam.name` ve `awayTeam.name` alanlarından oku. Skorda 0 geçerli bir değerdir. Eksik skoru çizgiyle göster. `startTimestamp` saniye cinsindeyse JavaScript için 1000 ile çarp. Lig ve stat için varsa `tournament.name` ve `venue.name` kullan.

### Kadro ve oyuncular

```js
const home = data.home?.players ?? [];
const starters = home.filter(p => p.substitute === false);
const bench = home.filter(p => p.substitute === true);
const official = data.confirmed === true;
```

Deplasman için `data.away` kullan. İlk 11'i dizinin ilk 11 elemanına göre seçme. Oyuncu adı `player.name`, numarası `shirtNumber`, kaptanlığı `captain`, diziliş `home.formation` alanındadır. Onay bilgisi yoksa “Kadro doğrulanmadı” göster.

| Bölüm | Alanlar ve gösterim |
|---|---|
| Oyuncular | `players` yolunda her oyuncunun `statistics` nesnesinde varsa `minutesPlayed`, `rating`, `goals`, `goalAssist` ve `expectedGoals` bulunur. |
| İstatistikler | `data[] → groups[] → items[]` sırasıyla gezilir. Dönemi `period` ile seç. Gösterim için `home` ve `away`, sayısal karşılaştırma için varsa `homeValue` ve `awayValue` kullan. |
| Olaylar | `incidentType`, `time`, `addedTime`, `isHome` ve `player.name` alanlarını oku. Değişiklikte `playerIn` ve `playerOut` gelebilir. |
| Hakem | `data.name` orta hakemdir. Yardımcı hakemler ve VAR ekibinin tam listesi sunulmaz. |

## Canlı bağlantı ve kanallar

Sunucu WebSocket bağlantısı açarken aynı Bearer başlığını gönderir. Standart tarayıcı WebSocket arayüzü özel Authorization başlığı ekleyemez. Tarayıcıya kendi sunucun üzerinden kullanıcı oturumuyla veri ilet.

```text
wss://api.example.com/v1/live
wss://api.example.com/v1/live/{id}
```

İlk adres genel listeyi, ikinci adres seçili maçı izler. Bağlantı açılınca Worker abonelikleri kendi başlatır. İstemciden `subscribe` veya başka JSON komutu gönderme. Yalnız düz metin `ping` gönderebilirsin. Dönen `pong` JSON olarak ayrıştırılmaz.

| Kanal | Sunucunun yapacağı işlem |
|---|---|
| `live-scores` | Tek nesneyi veya diziyi işle. Her satır için `eventId` ya da `id` ile ilgili kartı bul. |
| `match:{id}` | Gelen skor, süre ve maç durumu alanlarını güncelle. |
| `match:{id}:incidents` | Güncel olay listesini önceki listeyle değiştir. |
| `match:{id}:lineups` | Kadroları ve onay durumunu yenile. |
| `match:{id}:stats` | Dönem ve grup istatistiklerini yenile. |

### Mesajların anlamı

1. `connected` Worker'ın bağlantıyı kabul ettiğini gösterir. `channels` beklenen kanalları listeler.
2. `subscribed` kaynak aboneliğini doğrular. Paylaşılan akışa geç katılırsan bu mesajı tekrar almayabilirsin.
3. `snapshot` ilgili bölümün o andaki içeriğidir. Başlangıçta her kanal için gelmesi garanti edilmez.
4. `update` yeni veridir. `channel` üzerinden doğru bölüme yönlendir. Skor mesajı yalnızca bir alan taşıyabilir.
5. `error` veya `unavailable` geldiğinde ilgili bölümü “Güncel değil” olarak işaretle. Diğer kanalları işlemeye devam et.

HTTP 101 yalnızca bağlantının açıldığını gösterir. Veri testinde ayrıca bir `snapshot` veya `update` ara. Sessiz bir maçta skor değişikliği gelmeyebilir. Hakem ve bireysel oyuncu istatistikleri için ayrı canlı kanal yoktur.

## Skor ve bağlantı yönetimi

### Kısmi değişikliği birleştir

Ekrandaki skor 1-1 iken aşağıdaki mesaj gelirse yeni skor 2-1 olur. Nokta, JSON anahtarının parçasıdır. `data["homeScore.current"]` ile oku. Bazı mesajlarda iç içe `data.homeScore.current` biçimi de gelebilir.

```json
{
  "type": "update", "channel": "match:42",
  "data": {"eventId": 42, "homeScore.current": 2}
}
```

```js
const score = patch["homeScore.current"] ?? patch.homeScore?.current;
if (typeof score === "number") {
  state.homeScore = { ...state.homeScore, current: score };
}
```

Her maçı kendi kimliğiyle eşleştir. Gönderilmeyen tarafın skorunu koru. VAR sonrası skor düşebilir. Eski değerle en büyük olanı seçme. Bir olay listesi yenilendiğinde önceki diziyi değiştir. Böylece hem iptaller görünür hem de aynı golü iki kez göstermezsin.

### İlk yükleme ve yeniden bağlanma

1. Genel listeyi veya maç özetini bir kez al. Bağlantı açılırken gelen mesajları kısa süreli sıraya koy. REST yanıtı geldiğinde başlangıç durumunu oluştur ve bekleyen güncellemeleri sırayla uygula.
2. Aynı maçı izleyen kullanıcılara tek sunucu bağlantısından veri dağıt. İzleyici ayrılınca abonelik sayısını azalt. Son izleyici çıktığında bağlantıyı 1000 ile kapat.
3. Ağ hatasında veya 1011 kapanışında eski duruma “Bağlantı yenileniyor” etiketi ekle. Beklemeyi 1, 2, 4, 8, 16 ve 30 saniyeye çıkar. Aynı anda toplu denemeleri önlemek için küçük bir rastgele gecikme ekle.
4. Bağlantı geri gelince açık ekran için güncel REST özetini yeniden al. Geçmiş mesajlar tekrar oynatılmaz. Eksik bölümler için kotaya göre sınırlı bir yenileme yap.

Kullanıcı ekranı kapattıysa tekrar bağlanma. 1008 kapanışında önce gönderdiğin mesaj biçimini kontrol et. Örnek istemci yeniden bağlanmayı yönetir. Ekran durumunu ve REST ile yeniden eşitlemeyi uygulaman yönetir.

## Çalışan Node.js örneği

Örnek için Node.js 22.19 veya üzeri gerekir. `football.mjs` dosyasını sunucuda ayrı bir deneme klasörüne koy. Aşağıdaki komutları o klasörde çalıştır. Paketle birlikte gelen `.env.example` yalnızca bir şablondur.

```sh
npm init -y
npm install ws@8
printf '\n.env\n' >> .gitignore
cp -n .env.example .env
```

`.env` dosyasında kök adresi kontrol et ve `APP_TOKEN` değerini doldur. Üretimde gizli değişken yönetimi kullan. Terminaldeki ilk komut canlı maç sayısını ve varsa bir maç numarasını gösterir. İkincisi için 42 yerine güncel numarayı kullan.

```sh
node --env-file=.env football.mjs
node --env-file=.env football.mjs 42
```

Her çalıştırma bir REST isteği yapar ve yaklaşık 30 saniye dinler. `REST OK`, `open`, `connected` ve varsa kanal mesajlarını görürsün. Komut örneği yalnızca mesaj türlerini ve kanalları yazdırır.

### Kendi sunucuna ekle

Aşağıdaki parçayı aynı klasörde bir ES modülüne koy. `id` değerini seçilen maçtan al. Örnek, ilk REST isteği sürerken gelen skor değişikliklerini sıraya koyar.

```js
import { match, watch, mergeScore } from "./football.mjs";

export async function follow(id, render) {
  let state;
  const pending = [];
  const stop = watch({ id, onMessage(m) {
    if (m.channel !== "match:" + id || !m.data) return;
    if (!state) { pending.push(m.data); return; }
    state = mergeScore(state, m.data);
    render(state);
  }});
  try {
    const { data } = await match(id);
    state = pending.reduce(mergeScore, data);
    pending.length = 0;
    render(state);
    return stop;
  } catch (e) { stop(); throw e; }
}
```

`render` işlevi özeti yetkili izleyicilere iletir. `const stop = await follow(id, render)` ile başlat. Ekran kapanınca `stop()` çağır. Yeniden eşitleme için `watch` işlevinin `onState` bildirimlerini kullan.

## Hata çözümü ve teslim kontrolü

REST hatasında önce HTTP durumunu kontrol et. Worker'ın kendi hata gövdesi örneğin `{"error":"source_quota"}` döner. Ağ veya platform hatalarında gövde JSON olmayabilir.

| Durum | Anlamı | Yapılacak işlem |
|---|---|---|
| 401 | Token eksik veya geçersiz | Üretim tokenini ve Bearer başlığını doğrula. Otomatik denemeyi durdur. |
| 404 | Yol, tarih veya maç hatalı | `invalid_route` ile `not_found` ayrımını kontrol et. |
| 405 | Yöntem hatalı | HTTP isteğini GET yap. |
| 426 | WebSocket bekleniyor | WSS kullan ve aradaki sunucunun Upgrade başlığını ilettiğini kontrol et. |
| 429 | Kaynak kotası doldu | Otomatik sorguları kes. Varsa `Retry-After` değerini saniye olarak uygula. |
| 502 | Kaynak veya veri biçimi sorunu | Önceki durumu koru. Tekrarlarsa servis yöneticisine bildir. |
| 503 | Worker ayarı eksik | Servis yöneticisi iki gizli ayarı kontrol etmeli. |
| 504 | Kaynak zaman aşımı | Worker yaklaşık 9 saniye bekler. İstemcide 12 saniye gibi daha uzun bir süre seç. |

### Kota ve erişim

Aynı anda devam eden özdeş REST istekleri paylaşılabilir. Tamamlanan sonuç saklanmaz. Altı farklı maç bölümü altı ayrı kaynak çağrısı gerektirebilir. Her saniye sorgu yapmak yerine ilk görünümü REST ile al ve canlı değişiklikleri WebSocket üzerinden işle.

Yetkili uygulamanın kullanıcılarına yalnızca ihtiyaç duydukları bilgileri göster. Sağlayıcı anahtarını veya genel bir veri aktarım adresini kullanıcılara verme. Token sızarsa servis yöneticisi Worker ve uygulama sunucusundaki değeri birlikte yenilemeli.

### Yayına çıkmadan önce

- Sağlık kontrolü 200, başlıksız veri isteği 401, yetkili liste 200 dönüyor.
- Seçilen maçın takım adları doğru. 0-0 ile eksik skor ayırt ediliyor.
- WebSocket 101 sonrasında veri geliyor. Ağ kesilip açılınca çift abonelik oluşmuyor.
- Son izleyici çıktığında bağlantı kapanıyor. Günlüklerde erişim anahtarı yok.

Sorun bildirirken UTC zamanı, istek yolu, HTTP durumu veya kapanış kodu ile kanal adını paylaş. Tokeni ve ham maç yanıtını ekleme.
