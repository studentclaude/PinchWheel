# PinchWheel

Mouse tekerleğiyle, laptop touchpad'indeki iki parmak hareketi gibi akıcı yakınlaştırma (Windows).

Ekranı büyütmez. Windows'a sanal bir touchpad tanıtır ve tekerlek döndükçe imlecin olduğu
noktada iki parmak hareketi üretir.

> **Durum:** ilk prototip. Gerçek bilgisayarlarda akıcılık ayarı henüz yapılmadı.
> Plan: [docs/PLAN.md](docs/PLAN.md)

## Kullanım

`pinchwheel.exe` dosyasını çalıştır, açılan pencere durduğu sürece etkindir.

| Hareket | Sonuç |
|---|---|
| Sol Alt + tekerlek | İmlecin olduğu yerde yakınlaştırır / uzaklaştırır |
| Win + Alt + Z | Kilidi açar / kapatır; açıkken tekerlek tek başına yakınlaştırır |
| Ctrl + tekerlek | Değişmez, her zamanki gibi çalışır |

Seçenekler:

```
pinchwheel --demo          3 saniye sonra imlecin olduğu yerde kendi kendine dener
pinchwheel --diagnose      bu bilgisayarın hangi yöntemi desteklediğini gösterir
pinchwheel --speed 1.5     daha hızlı yakınlaştırır (0.1 - 5)
pinchwheel --smooth 70     daha yumuşak hareket, milisaniye (0 - 300)
pinchwheel --invert        tekerlek yönünü ters çevirir
```

## Gereksinimler

- En iyi sonuç: Windows 11 24H2 ve sonrası (sanal touchpad)
- Yedek yöntem: Windows 10 1809 ve sonrası (sanal dokunmatik ekran)

## Derleme

```
cargo test
cargo build --release
```

## Lisans

MIT
