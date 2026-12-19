# Local 401 fixture only. Trust is scoped to the temporary client's http.sslCAInfo.
$ErrorActionPreference="Stop"
$rsa=[Security.Cryptography.RSA]::Create(2048)
$request=[Security.Cryptography.X509Certificates.CertificateRequest]::new(
    "CN=127.0.0.1",$rsa,[Security.Cryptography.HashAlgorithmName]::SHA256,
    [Security.Cryptography.RSASignaturePadding]::Pkcs1)
$alt=[Security.Cryptography.X509Certificates.SubjectAlternativeNameBuilder]::new()
$alt.AddIpAddress([Net.IPAddress]::Loopback)
$request.CertificateExtensions.Add($alt.Build())
$temporary=$request.CreateSelfSigned([DateTimeOffset]::UtcNow.AddMinutes(-5),[DateTimeOffset]::UtcNow.AddMinutes(30))
# Schannel requires a key handle backed by its provider. Dispose the scoped
# imported certificate to release its key, without installing it in a store.
$cert=[Security.Cryptography.X509Certificates.X509Certificate2]::new($temporary.Export([Security.Cryptography.X509Certificates.X509ContentType]::Pfx))
$temporary.Dispose()
[IO.File]::WriteAllText((Join-Path (Get-Location) 'ca.pem'),$cert.ExportCertificatePem())
$server=[Net.Sockets.TcpListener]::new([Net.IPAddress]::Loopback,0)
$server.Start()
try {
    [Console]::WriteLine($server.LocalEndpoint.Port)
    $connection=$server.AcceptTcpClientAsync()
    if(!$connection.Wait(15000)){throw 'Local TLS client timeout'}
    $socket=$connection.Result
    $socket.ReceiveTimeout=5000
    $stream=[Net.Security.SslStream]::new($socket.GetStream(),$false)
    $stream.AuthenticateAsServer($cert)
    $reader=[IO.StreamReader]::new($stream)
    $first=$reader.ReadLine()
    if($first -notmatch '^GET /test.git/info/refs'){throw 'Unexpected request'}
    while($reader.ReadLine()){}
    $reply="HTTP/1.1 401 Unauthorized`r`nWWW-Authenticate: Basic realm=`"GitFlux`"`r`nContent-Length: 0`r`nConnection: close`r`n`r`n"
    $data=[Text.Encoding]::ASCII.GetBytes($reply)
    $stream.Write($data,0,$data.Length)
    $stream.Dispose()
    $socket.Dispose()
} finally {
    $server.Stop()
    $cert.Dispose()
    $rsa.Dispose()
}
