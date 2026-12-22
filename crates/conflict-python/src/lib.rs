//! Ephemeral Windows interpreter for conflict snapshots. No host Python fallback.
#[cfg(windows)]
mod windows;
use anyhow::{Result, ensure};

pub struct Output {
    pub report: String,
    pub data: Vec<u8>,
}

/// Each invocation, including verification, gets a new read-only directory
/// and identity. The script cannot write into the next invocation.
#[cfg(windows)]
pub fn run(code: &str, snapshots: &[(&str, &[u8])], stop: &dyn Fn() -> bool) -> Result<Output> {
    use std::{fs, io::Cursor};
    let dir = tempfile::Builder::new()
        .prefix("gfpy")
        .rand_bytes(20)
        .tempdir()?;
    let root = dir.path();
    ensure!(!stop(), "cancelled");
    let container = windows::Container::new(root)?;
    zip::ZipArchive::new(Cursor::new(
        include_bytes!(concat!(env!("OUT_DIR"), "/python.zip")).as_slice(),
    ))?
    .extract(root)?;
    fs::write(
        root.join("openpyxl.whl"),
        include_bytes!(concat!(env!("OUT_DIR"), "/openpyxl.whl")),
    )?;
    fs::write(
        root.join("et_xmlfile.whl"),
        include_bytes!(concat!(env!("OUT_DIR"), "/et_xmlfile.whl")),
    )?;
    fs::write(
        root.join("python313._pth"),
        "python313.zip\n.\nopenpyxl.whl\net_xmlfile.whl\n",
    )?;
    fs::write(root.join("runner.py"), include_str!("runner.py"))?;
    fs::write(root.join("action.txt"), code)?;
    for (name, data) in snapshots {
        ensure!(
            name.bytes().all(|b| b.is_ascii_alphanumeric()),
            "snapshot name"
        );
        fs::write(root.join(format!("in-{name}")), data)?;
    }
    let raw = container.run(root, stop, 32 * 1024 * 1024 + 65540)?;
    let offset = raw
        .windows(6)
        .position(|w| w == b"GFOUT\0")
        .ok_or_else(|| anyhow::anyhow!("missing Python response"))?;
    let raw = &raw[offset + 6..];
    ensure!(raw.len() >= 4, "missing Python response");
    let n = u32::from_le_bytes(raw[..4].try_into()?) as usize;
    ensure!(n <= 65536 && raw.len() >= 4 + n, "invalid Python response");
    Ok(Output {
        report: String::from_utf8(raw[4..4 + n].to_vec())?,
        data: raw[4 + n..].to_vec(),
    })
}

#[cfg(not(windows))]
pub fn run(_code: &str, _snapshots: &[(&str, &[u8])], _stop: &dyn Fn() -> bool) -> Result<Output> {
    anyhow::bail!("Windows x64 isolation required")
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;
    #[test]
    fn stop_terminates_running_script() {
        let start = std::time::Instant::now();
        let error = run("while True: pass", &[], &|| start.elapsed().as_secs() >= 2)
            .err()
            .unwrap();
        assert!(error.to_string().contains("stopped"), "{error}");
        assert!(start.elapsed().as_secs() < 12);
    }
    #[test]
    fn excel_and_isolation() -> Result<()> {
        let denied = tempfile::NamedTempFile::new()?;
        let listener = std::net::TcpListener::bind("127.0.0.1:0")?;
        let project = std::env::current_dir()?.join("Cargo.toml");
        assert!(project.exists());
        let code = format!(
            r#"
import openpyxl,io,subprocess,os,socket
assert 'PATH' not in os.environ
for path,mode in [({:?},'rb'),({:?},'rb'),('action.txt','wb')]:
    try: open(path,mode)
    except PermissionError: pass
    else: raise AssertionError('filesystem isolation')
try: subprocess.run(['python.exe','-V'])
except OSError: pass
else: raise AssertionError('child process')
try: socket.create_connection(("127.0.0.1",{}),timeout=1)
except OSError: pass
else: raise AssertionError("network isolation")
book=openpyxl.Workbook()
book.active['A1']='测试'
buf=io.BytesIO()
book.save(buf)
assert openpyxl.load_workbook(buf).active['A1'].value=='测试'
print('ok')
result=left
"#,
            denied.path(),
            project,
            listener.local_addr()?.port()
        );
        let v = run(&code, &[("left", b"\xff\0")], &|| false)?;
        assert_eq!(v.report.trim(), "ok");
        assert_eq!(v.data, b"\xff\0");
        Ok(())
    }
}
