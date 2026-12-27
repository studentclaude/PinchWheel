#[cfg(windows)]
fn main() {
    if let Err(error) = cli::run() {
        eprintln!("Hata: {error}");
        std::process::exit(1);
    }
}

#[cfg(not(windows))]
fn main() {
    eprintln!("PinchWheel yalnizca Windows'ta calisir.");
    std::process::exit(1);
}

#[cfg(windows)]
mod cli {
    use std::{error::Error, thread, time::Duration};

    use pinchwheel::core::motion::Feel;
    use pinchwheel::win::inject::{windows_build, Injector, Kind};
    use pinchwheel::win::{app, worker};

    // Plain ASCII: older consoles garble Turkish letters.
    const HELP: &str = "\
PinchWheel - mouse tekerlegiyle touchpad akiciliginda yakinlastirma

Kullanim: pinchwheel [secenekler]
  --speed <0.1-5>      Yakinlastirma hizi (varsayilan 1)
  --smooth <0-300>     Yumusaklik, milisaniye (varsayilan 45)
  --invert             Tekerlek yonunu ters cevir
  --device <touchpad|touch>
                       Sanal cihazi elle sec
  --demo               3 saniye sonra imlecin oldugu yerde kendi kendine dene
  --diagnose           Bu bilgisayarin destegini goster
  --help               Bu yardim";

    pub fn run() -> Result<(), Box<dyn Error>> {
        let mut feel = Feel::default();
        let (mut speed, mut kind, mut demo) = (1.0, None, false);
        let mut invert = false;

        let mut args = std::env::args().skip(1);
        while let Some(arg) = args.next() {
            match arg.as_str() {
                "--speed" => speed = number(&arg, args.next(), 0.1, 5.0)?,
                "--smooth" => feel.smoothing = number(&arg, args.next(), 0.0, 300.0)? / 1000.0,
                "--invert" => invert = true,
                "--device" => {
                    kind = Some(match args.next().as_deref() {
                        Some("touchpad") => Kind::Touchpad,
                        Some("touch") => Kind::Touchscreen,
                        _ => return Err("--device touchpad ya da touch olmali".into()),
                    })
                }
                "--demo" => demo = true,
                "--diagnose" => {
                    diagnose();
                    return Ok(());
                }
                "--help" | "-h" => {
                    println!("{HELP}");
                    return Ok(());
                }
                other => return Err(format!("bilinmeyen secenek: {other}\n\n{HELP}").into()),
            }
        }
        feel.per_notch *= if invert { -speed } else { speed };

        app::use_real_pixels();
        let mut device = match kind {
            Some(kind) => Injector::new(kind)?,
            None => Injector::best()?,
        };
        println!("Sanal cihaz: {}", name(device.kind()));

        if demo {
            println!("Imleci bir web sayfasinin uzerine getir; 3 saniye sonra deneme basliyor...");
            thread::sleep(Duration::from_secs(3));
            worker::demo(&mut device, feel)?;
            println!("Deneme bitti. Sayfa yakinlasip geri donduyse calisiyor.");
            return Ok(());
        }

        println!("Sol Alt + tekerlek : yakinlastir / uzaklastir");
        println!("Win + Alt + Z      : kilidi ac / kapat");
        println!("Kapatmak icin bu pencereyi kapat.");
        app::run(device, feel)?;
        Ok(())
    }

    fn number(name: &str, value: Option<String>, min: f64, max: f64) -> Result<f64, String> {
        value
            .and_then(|v| v.replace(',', ".").parse().ok())
            .filter(|v| (min..=max).contains(v))
            .ok_or_else(|| format!("{name} icin {min} ile {max} arasinda bir sayi gerekli"))
    }

    fn name(kind: Kind) -> &'static str {
        match kind {
            Kind::Touchpad => "touchpad",
            Kind::Touchscreen => "dokunmatik ekran (yedek)",
        }
    }

    fn diagnose() {
        println!("PinchWheel {}", env!("CARGO_PKG_VERSION"));
        println!("Windows build: {}", windows_build());
        for kind in [Kind::Touchpad, Kind::Touchscreen] {
            match Injector::new(kind) {
                Ok(_) => println!("{}: var", name(kind)),
                Err(error) => println!("{}: yok ({error})", name(kind)),
            }
        }
    }
}
