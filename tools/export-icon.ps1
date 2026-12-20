# Regenerate the Windows icon and 2x PNGs for the title bar and GitHub README.
# Only needed after changing the master PNG, never during a Cargo build.
$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName PresentationCore
$assets = Join-Path $PSScriptRoot '../apps/desktop/assets'
$source = [Windows.Media.Imaging.BitmapFrame]::Create([uri](Resolve-Path "$assets/gitflux.png").Path)
if ($source.PixelWidth -ne $source.PixelHeight -or $source.PixelWidth -lt 256) {
    throw 'Expected a square PNG of at least 256 pixels.'
}

$sizes = 16,20,24,28,32,36,40,44,48,64,96,128,256
$frames = foreach ($size in $sizes) {
    $scale = $size / $source.PixelWidth
    $transform = [Windows.Media.ScaleTransform]::new($scale, $scale)
    $bitmap = [Windows.Media.Imaging.TransformedBitmap]::new($source, $transform)
    if ($bitmap.PixelWidth -ne $size -or $bitmap.PixelHeight -ne $size) { throw "Invalid size $size" }
    $encoder = [Windows.Media.Imaging.PngBitmapEncoder]::new()
    $encoder.Frames.Add([Windows.Media.Imaging.BitmapFrame]::Create($bitmap))
    $stream = [IO.MemoryStream]::new()
    try {
        $encoder.Save($stream)
        [pscustomobject]@{ Size = $size; Bytes = $stream.ToArray() }
    } finally { $stream.Dispose() }
}

# ICONDIR, one 16-byte ICONDIRENTRY per size, then the transparent PNG frames.
$writer = [IO.BinaryWriter]::new([IO.File]::Create("$assets/gitflux.ico"))
try {
    $writer.Write([uint16]0)
    $writer.Write([uint16]1)
    $writer.Write([uint16]$frames.Count)
    $offset = 6 + 16 * $frames.Count
    foreach ($frame in $frames) {
        $side = [byte]($frame.Size % 256)
        $writer.Write([byte[]]@($side, $side, 0, 0))
        $writer.Write([uint16]1)
        $writer.Write([uint16]32)
        $writer.Write([uint32]$frame.Bytes.Length)
        $writer.Write([uint32]$offset)
        $offset += $frame.Bytes.Length
    }
    foreach ($frame in $frames) { $writer.Write($frame.Bytes) }
} finally { $writer.Dispose() }
foreach ($size in 48,128) {
    [IO.File]::WriteAllBytes("$assets/gitflux-$size.png", ($frames | Where-Object Size -eq $size).Bytes)
}
