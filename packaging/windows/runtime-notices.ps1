# Include the upstream notices from the exact archives used for the executable.
param([string]$BuildDirectory, [IO.TextWriter]$Writer)
$components = Get-ChildItem -LiteralPath (Join-Path $BuildDirectory 'release/build') -Directory -Filter 'conflict-python*'
$manifest = Get-Content -Raw -LiteralPath (Join-Path $PSScriptRoot '../../crates/conflict-python/runtime.ps1')
foreach ($name in 'python.zip','openpyxl.whl','et_xmlfile.whl') {
    $file = $components | Get-ChildItem -Recurse -File -Filter $name |
        Where-Object { $manifest.Contains((Get-FileHash -Algorithm SHA256 -LiteralPath $_.FullName).Hash) } |
        Select-Object -First 1
    if (!$file) { throw "Verified runtime archive missing: $name" }
    $archive = [IO.Compression.ZipFile]::OpenRead($file.FullName)
    try {
        $notices = @($archive.Entries | Where-Object Name -Match '^(LICENSE|LICENCE|COPYING|NOTICE)([._-]|$)')
        if (!$notices.Count) { throw "Missing notices in $name" }
        foreach ($entry in $notices) {
            $Writer.WriteLine("=== $name | $($entry.FullName) ===")
            $text = [IO.StreamReader]::new($entry.Open())
            try { $Writer.WriteLine($text.ReadToEnd()) } finally { $text.Dispose() }
        }
    } finally { $archive.Dispose() }
}
