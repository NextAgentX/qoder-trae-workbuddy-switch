# WorkBuddy Switch Çok Dilli Kullanım Kılavuzu (Türkçe)

> Sürüm tarihi: 30.12.2026 · `next_version` çift yönlü birleştirme arayüzü ve arka uç sözleşmeleri için geçerlidir

## 1. Arayüz Dili ve 8 Dil Desteği

WorkBuddy Switch arayüzü sekiz dili destekler: Basitleştirilmiş Çince (`zh`), Geleneksel Çince (`zh-TW`), İngilizce (`en`), Almanca (`de`), Japonca (`ja`), Korece (`ko`), Rusça (`ru`) ve Türkçe (`tr`).

Dil ayarı **Ayarlar** sayfasındaki **Arayüz Dili** satırında bulunur. Hızlı Çince ve İngilizce düğmelerinin yanına sekiz dilin tamamını sunan açılır liste (`FusionLanguageSwitcher`) eklenmiştir. Dili değiştirdiğinizde seçim anında geçerli pencereye uygulanır ve iki yere kaydedilir:
1. `localStorage` içindeki `buddy-switch.language` anahtarına yazılır; böylece uygulama bir sonraki açılışta ilk ekranı seçtiğiniz dilde titreme olmadan gösterir.
2. Arka uç tercih dosyasındaki `app_prefs.language` alanına yazılır. Arka uç normalleştiricisi yalnızca boş metni (`""`, henüz belirlenmedi anlamında) veya sekiz geçerli dil kodundan birini kabul eder; başka bir metin gönderilirse reddederek `""` değerine döner. Uygulama başlangıcında ve diğer pencerelerde `applyBackendLocale` bu değeri okuyup dili eşitler.

**Çeviri kapsamı hakkında açık bilgilendirme**: Toplam **413 çekirdek anahtar** sekiz dilin tamamında yüzde 100 gerçek çeviriye sahiptir. Denetim betiği, çeviri yerine doğrudan İngilizce metin kopyalanmasını, eksik yer tutucuları (`{name}`) veya yanlış yazı sisteminin kullanılmasını otomatik olarak engeller. Kalan **4.325 genişletme (çekirdek dışı) anahtar** şu anda `zh` ve `en` dillerinde eksiksizdir. Diğer altı dil paketi yalnızca 413 çekirdek anahtarı gerektiğinde yükler (toplam 4.738 anahtarın yaklaşık **%8,7**'si). Henüz çevrilmemiş bir genişletme anahtarı istendiğinde arayüz boş alan veya teknik anahtar adı göstermek yerine temel İngilizce metne düzgün biçimde geri döner. Bu oranlar her derlemede `scripts/check-i18n-parity.cjs` tarafından ölçülür.

## 2. Veri Dizini ve Yalıtılmış Çalıştırma

Masaüstü uygulamasının varsayılan veri dizini kullanıcının ana klasöründeki `.buddy-switch/` klasörüdür. Komut satırı ön kontrolleri veya otomatik betikler çalıştırırken `BUDDY_SWITCH_HOME` ortam değişkenini ayrı bir geçici klasöre ayarlayın; böylece gerçek hesap veritabanlarına dokunulmaz. Testler ve prova çalışmaları gerçek `.buddy-switch` dizinine kesinlikle yazmamalıdır.

## 3. Yapılandırma Yazımı ve Mod Değişiminde İki Aşamalı Onay

Birleştirme panelindeki yapılandırma işlemi yazma (`fusion_exec_config_apply`) ve doğrudan/bağlantı (proxy) modu geçişi (`fusion_exec_mode_switch`) **iki aşamalı güvenlik onayına** bağlıdır:
- Kullanıcı onay düğmesine basmadan önce veya yerel ön kontrol başarısız olduğunda çalıştırıcı arka uç çağrısı **sıfır kez** yapılır;
- Yalnızca açık onaydan sonra isteğe `confirm: true` eklenir; arka uç da `confirm` değeri `Some(true)` olmadıkça diske yazma işlemini kesinlikle reddeder.
- **D75** kararı gereği ağ üzerinden gelen `configUrl` bağlantısıyla toplu yapılandırma üzerine yazma işlemi reddedilir. Yalnızca belirtilen kök dizin içinde doğrulanmış yerel JSON verileri, sembolik bağ koruması ve geri alma günlüğü (işlem günlüğü) ile atomik biçimde yazılır.

## 4. Şifreli Yedekleme ve Geri Yükleme Provası (`.buddy-backup`)

Şifreli yedekleme zarfı anahtar türetmek için PBKDF2-HMAC-SHA256 (varsayılan **600.000** yineleme) ve doğrulamalı şifreleme için AES-256-GCM kullanır. Genel başlık bilgileri (sürüm, yineleme sayısı, tuz değeri) ek doğrulama verisi (AAD) olarak şifreli metne bağlanır; başlıktaki tek bir alanın değiştirilmesi bile bütünlük doğrulamasını başarısız kılar. Düz metin üst sınırı 16 MiB, zarf kapsayıcı üst sınırı 32 MiB'dir.

Gerçek dizini değiştirmeden önce her zaman geri yüklemeyi ayrı bir geçici klasörde deneyin ve her dosyanın SHA-256 özetini karşılaştırın. Tekrarlanabilir prova için `scripts/rehearse-config-backup.py` betiğini kullanın: betik kaynak dizini salt okunur biçimde kullanır, geçici düz metin dosyalarını `finally` bloğunda siler ve prova parolasını Windows DPAPI ile şifreleyerek saklar. Parola asla düz metin olarak diske yazılmaz, komut satırı bağımsız değişkenlerinde yer almaz ve günlüklere basılmaz. Yanlış parola veya değiştirilmiş şifreli veri her durumda reddedilir.

## 5. CLI'da Yan Etkisiz `--help` ve `--json` Sözleşmeleri

Hafif komut satırı programı `buddy-switch` (`crates/buddy-switch-cli`) herhangi bir iş mantığından önce yardım isteğini denetler. `-h` veya `--help` bağımsız değişkenlerin neresinde olursa olsun dosya oluşturmadan, veritabanı açmadan, ağ bağlantı noktası dinlemeden ve arka plan süreci başlatmadan yardım metnini yazdırır ve `0` çıkış koduyla kapanır. `buddy-switch cli-contract-manifest` komutu eksiksiz statik komut ağacını JSON olarak verir. `gateway-key` grubu üst kaynaktaki **29 gerçek standart alt komutun** tümünü (artan `group` ve `masking` eş adlarıyla birlikte 31 anahtar sözcük) destekler ve her biri `--help` ile yapılandırılmış `--json` sözleşme çıktısını verir. Ana uygulamaya bağlanmamış yazma komutları sessizce başarılı olmuş gibi yapmak yerine `2` çıkış koduyla güvenli biçimde durur (fail-closed).

## 6. Sıkça Sorulan Sorular

- **Dil değiştirdikten sonra bazı az kullanılan sayfalar hâlâ İngilizce görünüyor**: Bu durum çekirdek dışı genişletme anahtarları için tasarlanmış normal geri dönüş davranışıdır. Ana düğmeler, onay pencereleri ve güvenlik uyarıları tamamen gerçek Türkçe çeviridir.
- **Uygulama yeniden açılınca dil sıfırlanıyor**: Başka bir istemcinin `app_prefs.language` alanını boş metinle ezmediğinden emin olun. Arka uca kaydetme hatası bildirimi görünse bile seçtiğiniz dil mevcut pencerenin oturumu boyunca geçerli kalır.
