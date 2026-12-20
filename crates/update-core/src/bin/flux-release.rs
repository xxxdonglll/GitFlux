//! Offline packager. Read secret material only after compilation, via stdin.
use anyhow::{Context, Result, ensure};
use ring::{
    rand::SystemRandom,
    signature::{Ed25519KeyPair, KeyPair},
};
use std::{
    env,
    fs::{self, File},
    io::{Read, Write},
    path::Path,
};
use update_core::*;
use zip::write::SimpleFileOptions;

fn main() -> Result<()> {
    let args: Vec<_> = env::args().collect();
    if args.get(1).is_some_and(|s| s == "init") {
        let k = Ed25519KeyPair::generate_pkcs8(&SystemRandom::new())
            .map_err(|_| anyhow::anyhow!("key generation failed"))?;
        ensure!(
            !std::io::IsTerminal::is_terminal(&std::io::stdout()),
            "redirect key into protected storage"
        );
        println!("{}", hex(k.as_ref()));
        return Ok(());
    }
    let mut secret = String::new();
    std::io::stdin().take(1024).read_to_string(&mut secret)?;
    let key = Ed25519KeyPair::from_pkcs8(&unhex(&secret)?)
        .map_err(|_| anyhow::anyhow!("invalid private key"))?;
    let public = hex(key.public_key().as_ref());
    if args.get(1).is_some_and(|s| s == "public") {
        println!("{public}");
        return Ok(());
    }
    ensure!(
        public == PUBLIC.trim(),
        "signing key does not match pinned public key"
    );
    ensure!(
        args.len() == 5,
        "usage: flux-release <payload> <launcher> <out> <notes>"
    );
    let source = Path::new(&args[1]);
    let launcher = Path::new(&args[2]);
    let out = Path::new(&args[3]);
    let v = env!("CARGO_PKG_VERSION");
    stable(v)?;
    fs::create_dir_all(out)?;
    let hashes = FILES
        .map(|name| -> Result<String> { hash(File::open(source.join(name))?) })
        .into_iter()
        .collect::<Result<Vec<_>>>()?;
    let receipt = serde_json::to_vec(&Receipt {
        version: v.into(),
        hashes: hashes.try_into().ok().context("missing payload")?,
    })?;
    let mut release = Release {
        version: v.into(),
        product: PRODUCT.into(),
        length: 0,
        sha256: String::new(),
        notes: fs::read_to_string(&args[4])?.trim().to_owned(),
    };
    let portable = out.join(release.filename());
    let mut z = zip::ZipWriter::new(File::create(&portable)?);
    let opt = SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);
    z.start_file("GitFlux.exe", opt)?;
    std::io::copy(&mut File::open(launcher)?, &mut z)?;
    z.start_file("current", opt)?;
    z.write_all(v.as_bytes())?;
    for file in FILES {
        z.start_file(format!("versions/{v}/{file}"), opt)?;
        std::io::copy(&mut File::open(source.join(file))?, &mut z)?;
    }
    z.start_file(format!("versions/{v}/receipt.json"), opt)?;
    z.write_all(&receipt)?;
    z.start_file(format!("versions/{v}/receipt.sig"), opt)?;
    z.write_all(key.sign(&receipt).as_ref())?;
    drop(z.finish()?);
    release.length = portable.metadata()?.len();
    release.sha256 = hash(File::open(&portable)?)?;
    release.validate()?;
    let json = serde_json::to_vec_pretty(&release)?;
    let sig = key.sign(&json);
    let verified = Release::parse(&json, sig.as_ref())?;
    let scratch = tempfile::tempdir()?;
    unpack(File::open(&portable)?, &verified, scratch.path())?;
    fs::write(out.join(MANIFEST), &json)?;
    fs::write(out.join(format!("{MANIFEST}.sig")), sig.as_ref())?;
    let mut setup = File::create(out.join(format!("GitFlux-{v}-win-x64-Setup.exe")))?;
    for path in [launcher, &portable] {
        std::io::copy(&mut File::open(path)?, &mut setup)?;
    }
    setup.write_all(&json)?;
    setup.write_all(sig.as_ref())?;
    setup.write_all(&(json.len() as u64).to_le_bytes())?;
    setup.write_all(FOOTER)?;
    setup.sync_all()?;
    println!("Verified {} ({})", release.filename(), release.sha256);
    Ok(())
}
