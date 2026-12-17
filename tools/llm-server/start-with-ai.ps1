$ErrorActionPreference = 'Stop'
$port = 8090
$address = "127.0.0.1:$port"
$url = "http://$address"
$timeout = 120
$version = '2.1.332'
$provider = 'claude-code-main'
$data = Join-Path $env:LOCALAPPDATA 'BilateralCoordination\llm-server'
$config = Join-Path $data '.env'
$log = Join-Path $data 'llm-server.log'
$serverExe = Join-Path $PSScriptRoot 'llm-server.exe'
$appExe = Join-Path $PSScriptRoot 'BilateralCoordination.exe'
$server = $null

function New-Secret {
    $bytes = New-Object byte[] 32
    $rng = [Security.Cryptography.RandomNumberGenerator]::Create()
    try { $rng.GetBytes($bytes) } finally { $rng.Dispose() }
    [Convert]::ToBase64String($bytes)
}

function Get-Settings {
    [IO.Directory]::CreateDirectory($data) | Out-Null
    $sid = [Security.Principal.WindowsIdentity]::GetCurrent().User
    $acl = [Security.AccessControl.FileSecurity]::new()
    $acl.SetAccessRuleProtection($true, $false)
    $acl.AddAccessRule([Security.AccessControl.FileSystemAccessRule]::new($sid, 'FullControl', 'Allow'))
    if (![IO.File]::Exists($config)) {
        $admin = New-Secret
        do { $runtime = New-Secret } while ($runtime -ceq $admin)
        $lines = @("LLM_SERVER_ADMIN_TOKEN=$admin", "LLM_SERVER_RUNTIME_TOKEN=$runtime",
                   "LLM_SERVER_MASTER_KEY=$(New-Secret)")
        $file = [IO.File]::Create($config + ".$PID.tmp", 4096, [IO.FileOptions]::None, $acl)
        try {
            $bytes = [Text.Encoding]::UTF8.GetBytes($lines -join [Environment]::NewLine)
            $file.Write($bytes, 0, $bytes.Length)
        } finally { $file.Dispose() }
        try { [IO.File]::Move($file.Name, $config) } finally { [IO.File]::Delete($file.Name) }
    } else {
        [IO.File]::SetAccessControl($config, $acl)
    }
    $settings = @{}
    foreach ($line in [IO.File]::ReadAllLines($config)) {
        if ($line -match '^\s*(LLM_SERVER_\w+)\s*=\s*(.*?)\s*$') {
            $settings[$Matches[1]] = $Matches[2].Trim('"', "'")
        }
    }
    foreach ($key in 'ADMIN_TOKEN','RUNTIME_TOKEN','MASTER_KEY') {
        if (!$settings["LLM_SERVER_$key"]) { throw '設定不完整' }
    }
    if ($settings.LLM_SERVER_ADMIN_TOKEN -ceq $settings.LLM_SERVER_RUNTIME_TOKEN -or
        [Convert]::FromBase64String($settings.LLM_SERVER_MASTER_KEY).Length -ne 32) { throw '設定錯誤' }
    return $settings
}

function New-ChildInfo($exe, $directory) {
    $info = [Diagnostics.ProcessStartInfo]::new($exe)
    $info.UseShellExecute = $false
    $info.WorkingDirectory = $directory
    foreach ($name in @($info.EnvironmentVariables.Keys)) {
        if ($name -like 'LLM_SERVER_*' -or $name -eq 'LLM_API_KEY') {
            $info.EnvironmentVariables.Remove($name)
        }
    }
    return $info
}

# 只寫入伺服器的診斷訊息，過濾憑證。
function Write-ServerLog {
    while ($script:pending -and $script:pending.IsCompleted) {
        $line = $script:pending.Result
        if ($null -eq $line) { $script:pending = $null; break }
        foreach ($key in 'ADMIN_TOKEN','RUNTIME_TOKEN','MASTER_KEY') {
            $line = $line.Replace($settings["LLM_SERVER_$key"], '[已隱藏]')
        }
        [IO.File]::AppendAllText($log, $line + [Environment]::NewLine)
        $script:pending = $server.StandardError.ReadLineAsync()
    }
}

function Confirm-Server {
    Write-ServerLog
    if ($server.HasExited) {
        $script:message = "AI 伺服器已停止。請確認連接埠 $port 未被占用，並查看 $log"
        throw '伺服器已停止'
    }
}

try {
    Write-Host '正在準備 AI 摘要，這個視窗不要關。'
    $message = '找不到 BilateralCoordination.exe。請把壓縮檔解壓縮到 App 資料夾。'
    if (![IO.File]::Exists($appExe)) { throw $message }
    $message = '找不到 llm-server.exe，請重新解壓縮。'
    if (![IO.File]::Exists($serverExe)) { throw $message }
    $message = "無法使用本機連接埠 $port，可能已被占用。請先關閉占用它的程式。"
    $probe = [Net.Sockets.TcpListener]::new([Net.IPAddress]::Loopback, $port)
    $probe.ExclusiveAddressUse = $true
    try { $probe.Start() } finally { $probe.Stop() }

    $message = "無法建立或使用設定，請檢查檔案權限與內容：$config"
    $settings = Get-Settings
    $prefix = Join-Path $PSScriptRoot 'claude-cli'
    $bundled = Join-Path $prefix 'node_modules\@anthropic-ai\claude-code\bin\claude.exe'
    $cli = $settings.LLM_SERVER_CLAUDE_EXECUTABLE, $env:LLM_SERVER_CLAUDE_EXECUTABLE, $bundled |
        Where-Object { $_ -and [IO.File]::Exists($_) } | Select-Object -First 1
    if (!$cli) {
        $message = '找不到 npm。請先安裝含 npm 的 Node.js，再重新啟動。'
        $npm = Get-Command npm.cmd -CommandType Application -ErrorAction SilentlyContinue | Select-Object -First 1
        if (!$npm) { throw $message }
        $message = '未安裝 Claude CLI，無法啟用 AI 摘要。'
        if ((Read-Host "要用 npm 安裝 Claude CLI $version 嗎？(Y/N)") -ne 'Y') { throw $message }
        $message = "安裝 Claude CLI $version 失敗，請檢查網路與資料夾權限。"
        & $npm.Source install --prefix $prefix "@anthropic-ai/claude-code@$version" *> $null
        if ($LASTEXITCODE -ne 0 -or ![IO.File]::Exists($bundled)) { throw $message }
        $cli = $bundled
    }
    $cli = (Get-Item -LiteralPath $cli).FullName
    $message = "Claude CLI 無法執行或版本不符。伺服器只接受 $version (Claude Code)。"
    $actual = & $cli --version 2>$null
    if ($LASTEXITCODE -ne 0 -or "$actual".Trim() -cne "$version (Claude Code)") { throw $message }
    $auth = $settings.LLM_SERVER_CLAUDE_AUTH_FILE
    if (!$auth) { $auth = $env:LLM_SERVER_CLAUDE_AUTH_FILE }
    if (!$auth) { $auth = Join-Path $env:USERPROFILE '.claude\.credentials.json' }
    $quoted = $cli.Replace("'", "''")
    $message = "找不到 Claude 登入檔。請在 PowerShell 執行以下指令，登入後再重新啟動：" +
               [Environment]::NewLine + "& '$quoted' auth login"
    if (![IO.File]::Exists($auth)) { throw $message }

    $message = "AI 伺服器啟動失敗，請查看 $log"
    $info = New-ChildInfo $serverExe $data
    # 共用這個視窗：使用者直接按 X 時，伺服器會一起收到關閉訊號，不會留在背景占住連接埠。
    $info.CreateNoWindow = $false
    $info.RedirectStandardError = $true
    foreach ($key in 'ADMIN_TOKEN','RUNTIME_TOKEN','MASTER_KEY') {
        $info.EnvironmentVariables["LLM_SERVER_$key"] = $settings["LLM_SERVER_$key"]
    }
    $info.EnvironmentVariables['LLM_SERVER_ADDR'] = $address
    $info.EnvironmentVariables['LLM_SERVER_DB_PATH'] = Join-Path $data 'llm-provider.db'
    $info.EnvironmentVariables['LLM_SERVER_PROVIDER_TIMEOUT'] = "$($timeout)s"
    $info.EnvironmentVariables['LLM_SERVER_CLAUDE_EXECUTABLE'] = $cli
    $info.EnvironmentVariables['LLM_SERVER_CLAUDE_AUTH_FILE'] = [IO.Path]::GetFullPath($auth)
    $server = [Diagnostics.Process]::Start($info)
    $script:pending = $server.StandardError.ReadLineAsync()
    $deadline = [DateTime]::UtcNow.AddSeconds($timeout)
    while ($true) {
        Confirm-Server
        try {
            Invoke-RestMethod "$url/healthz" -UseBasicParsing -TimeoutSec 2 -MaximumRedirection 0 | Out-Null
            break
        } catch {
            if ([DateTime]::UtcNow -ge $deadline) { throw }
            Start-Sleep -Milliseconds 250
        }
    }
    # 確認監聽者是剛啟動的程序，才送管理憑證。
    Confirm-Server
    $message = "無法確認連接埠 $port 由本次啟動的伺服器使用。"
    $pattern = "^\s*TCP\s+127\.0\.0\.1:$port\s+0\.0\.0\.0:0\s+\S+\s+$($server.Id)\s*$"
    if (!( & "$env:SystemRoot\System32\netstat.exe" -ano -p tcp | Select-String $pattern)) { throw $message }
    $request = @{
        Headers = @{ Authorization = "Bearer $($settings.LLM_SERVER_ADMIN_TOKEN)" }
        TimeoutSec = $timeout
        UseBasicParsing = $true
        MaximumRedirection = 0
    }
    $message = 'Claude CLI 或登入尚未就緒，請確認安裝並重新登入。'
    $status = Invoke-RestMethod "$url/v1/harnesses" @request
    $claude = $status.harnesses | Where-Object { $_.type -eq 'claude_code' }
    if (!$claude.executable_configured -or !$claude.local_login_configured) { throw $message }
    $message = "無法設定 AI 摘要服務，請查看 $log"
    $providers = Invoke-RestMethod "$url/v1/providers" @request
    if ($providers.id -cnotcontains $provider) {
        $body = @{
            id = $provider
            name = 'Claude Code Main'
            type = 'claude_code'
            base_url = ''
            default_model = 'claude-sonnet-4-6'
            config = @{ auth_mode = 'local_login' }
            enabled = $true
        } | ConvertTo-Json
        Invoke-RestMethod "$url/v1/providers" @request -Method Post -ContentType 'application/json' -Body $body | Out-Null
    }
    Confirm-Server
    $message = '無法啟動 BilateralCoordination.exe，請確認 App 已完整解壓縮。'
    $info = New-ChildInfo $appExe $PSScriptRoot
    $info.EnvironmentVariables['LLM_BASE_URL'] = $url
    $info.EnvironmentVariables['LLM_MODEL'] = $provider
    $info.EnvironmentVariables['LLM_API_KEY'] = $settings.LLM_SERVER_RUNTIME_TOKEN
    $app = [Diagnostics.Process]::Start($info)
    Write-Host 'AI 摘要已就緒。這個視窗不要關，關閉 App 後伺服器會自動停止。'
    while (!$app.WaitForExit(300)) { Confirm-Server }
    Confirm-Server
} catch {
    if ($server -and $server.HasExited) { $message = "AI 伺服器已停止。請檢查連接埠 $port 與 $log" }
    Write-Host $message -ForegroundColor Red
    exit 1
} finally {
    if ($server) {
        if (!$server.HasExited) { $server.Kill() }
        $server.WaitForExit()
        Write-ServerLog
        $server.Dispose()
    }
}
