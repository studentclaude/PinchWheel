# PinchWheel proje planı

**Amaç:** Mouse tekerleğini, imlecin olduğu noktada çalışan gerçek bir touchpad
yakınlaştırmasına çevirmek. Ekran büyüteci değildir.

## Yöntem

| Sıra | Yöntem | Ne zaman |
|---|---|---|
| 1 | Sanal touchpad (`CreateSyntheticPointerDevice2`, `PT_TOUCHPAD`) | Windows 11 24H2 (build 26100) ve sonrası |
| 2 | Sanal dokunmatik ekran (`CreateSyntheticPointerDevice`, `PT_TOUCH`) | Windows 10 1809 ve sonrası |
| 3 | Ctrl + küçük tekerlek adımları | Pinch tanımayan eski programlar (planlanıyor) |

## Kullanım

- **Sol Alt + tekerlek:** basılı tuttuğun sürece yakınlaştırır.
- **Win + Alt + Z:** kilidi açar/kapatır. Kilit açıkken tekerlek tek başına yakınlaştırır.
- Ctrl + tekerlek ve Shift + tekerlek değişmez.

## Aşamalar

1. **Prototip ve çekirdek:** hareket motoru, sanal parmaklar, tekerlek yakalama, testler
2. **Gerçek bilgisayarda akıcılık ayarı**
3. **Arayüz:** saat yanında simge, ayarlar, hariç tutma listesi, Windows ile başlatma
4. **Uyumluluk:** Chrome, Edge, Firefox, Office, Fotoğraflar, PDF, Figma, Haritalar
5. **Yayın:** kurulum dosyası, taşınabilir sürüm

## Bilinen sınırlar

- Touchpad ile yakınlaşmayan bir program bununla da akıcı yakınlaşmaz.
- Yönetici olarak çalışan pencerelerde çalışmaz.
