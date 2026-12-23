# Serves this folder's test pages on port 9334 and returns the server's process once it answers.
param([Parameter(Mandatory)][string]$Log)
$server = Start-Process python -PassThru -ArgumentList '-u', '-m', 'http.server', '9334', '--bind', '127.0.0.1', '--directory', "`"$PSScriptRoot`"" -RedirectStandardError $Log
for ($attempt = 0; $attempt -lt 40; $attempt++) {
    try {
        $null = Invoke-WebRequest 'http://127.0.0.1:9334/'
        return $server
    }
    catch { Start-Sleep -Milliseconds 250 }
}
$server.Kill()
throw 'the test server did not start'
