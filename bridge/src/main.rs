use anyhow::{Context, Result, bail};
use futures::StreamExt;
use saab_core::update::Command;
use saab_core::wire::Packet;
use saab_link::image::{Image, signing_key, uf2};
use saab_link::link::{Link, adapter};
use saab_link::{car, obd, report, server, stress};
use std::time::Duration;

const USAGE: &str = "\
saab-link                      run the MCP server on stdin and stdout
saab-link watch                print what the Pico hears
saab-link ask QUESTION         ask the engine computer, for example \"engine speed\" or codes
saab-link report OUT.html      turn recordings, read from stdin, into a page
saab-link update APP.elf       install firmware over Bluetooth
saab-link stress A.elf B.elf   test the Pico without a car (B must be a different build from A)
saab-link pubkey FILE          write the public half of the signing key, creating the key if needed
saab-link uf2 BOOT.elf APP.elf OUT.uf2   build the first image, for the Pico's USB drive
saab-link usb-boot             restart a development build as a USB drive";

fn load(path: &str) -> Result<Image> {
    Image::from_elf(&std::fs::read(path).with_context(|| path.to_string())?)
}

#[tokio::main]
async fn main() -> Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    let connect = async || {
        let adapter = adapter().await?;
        let link = Link::connect(&adapter, Duration::from_secs(30)).await?;
        anyhow::Ok((adapter, link))
    };
    match args[..] {
        [] => server::run().await,
        ["report", out] => Ok(std::fs::write(out, report::page(&std::io::read_to_string(std::io::stdin())?)?)?),
        ["pubkey", path] => Ok(std::fs::write(path, signing_key()?.verifying_key().to_bytes())?),
        ["uf2", boot, app, out] => {
            // An erased state sector tells the bootloader there is no update pending.
            let state = Image { base: 0x1000_6000, bytes: vec![0xFF; 4096] };
            Ok(std::fs::write(out, uf2(&[load(boot)?, state, load(app)?]))?)
        }
        ["update", app] => {
            let image = load(app)?;
            let (adapter, link) = connect().await?;
            println!("running {}", link.build().await?.version);
            let mut shown = 0;
            let (_, build) = link
                .update(&adapter, &image.bytes, &signing_key()?, |at| {
                    let percent = at * 100 / image.bytes.len();
                    if percent >= shown {
                        println!("{percent}%");
                        shown = percent + 10;
                    }
                })
                .await?;
            println!("now running {}", build.version);
            Ok(())
        }
        ["watch"] => {
            let (_, link) = connect().await?;
            println!("{:?}", link.build().await?);
            let mut packets = Box::pin(link.packets().await?);
            while let Some(packet) = packets.next().await {
                match packet {
                    Packet::Status(s) => println!("{s:?}"),
                    Packet::Frames { frames, .. } => {
                        for s in frames {
                            println!("{:>9} {:?} {:03X} {}", s.ms, s.bus, s.frame.id, car::hex(&s.frame.data));
                        }
                    }
                }
            }
            bail!("the Pico disconnected")
        }
        ["ask", what] => {
            let request = obd::parse(what)?;
            let (_, link) = connect().await?;
            let mut packets = Box::pin(link.packets().await?);
            println!("{}", obd::explain(request, &link.question(&mut packets, request, |_| Ok(())).await?)?);
            Ok(())
        }
        ["usb-boot"] => connect().await?.1.command(Command::UsbBoot).await,
        ["stress", a, b] => {
            let (a, b) = (load(a)?, load(b)?);
            let (adapter, link) = connect().await?;
            println!("running   {}", link.build().await?.version);
            println!("traffic   {}", stress::traffic(&link, 30).await?);
            println!("sending   {}", stress::sending(&link).await?);
            let (link, report) = stress::reconnects(&adapter, link, 10).await?;
            println!("reconnect {report}");
            println!("forgery   {}", stress::forged_update(&link).await?);
            let (link, report) = stress::interrupted_update(&adapter, link, &a).await?;
            println!("update    {report}");
            let (link, report) = stress::rollback(&adapter, link, &b).await?;
            println!("rollback  {report}");
            println!("traffic   {}", stress::traffic(&link, 10).await?);
            println!("all passed");
            Ok(())
        }
        _ => bail!("{USAGE}"),
    }
}
