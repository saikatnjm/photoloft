# Photoloft installer for Windows (64-bit). No admin needed.
#
#   irm https://photoloft.pages.dev/install.ps1 | iex
#
# Downloads a release from GitHub, checks its SHA-256 against the release's SHA256SUMS.txt,
# installs to %LOCALAPPDATA%\Programs\Photoloft and adds a Start menu shortcut. Run it again to update.
# One version:  $env:PHOTOLOFT_VERSION='v0.1.0'; irm https://photoloft.pages.dev/install.ps1 | iex
& {
    $ErrorActionPreference = 'Stop'
    $ProgressPreference = 'SilentlyContinue'   # the progress bar makes downloads very slow on PowerShell 5.1
    [Net.ServicePointManager]::SecurityProtocol = [Net.SecurityProtocolType]::Tls12
    if (-not [Environment]::Is64BitOperatingSystem) { throw 'Photoloft needs 64-bit Windows.' }

    $repo = 'saikatnjm/photoloft'
    $file = 'photoloft-windows-x86_64.zip'
    $url = if ($env:PHOTOLOFT_VERSION) { "https://github.com/$repo/releases/download/v$($env:PHOTOLOFT_VERSION.TrimStart('v'))" }
           else { "https://github.com/$repo/releases/latest/download" }
    $dir = Join-Path $env:LOCALAPPDATA 'Programs\Photoloft'
    $exe = Join-Path $dir 'photoloft.exe'
    $tmp = Join-Path ([IO.Path]::GetTempPath()) ([guid]::NewGuid())
    New-Item -ItemType Directory -Force -Path $tmp | Out-Null

    try {
        Write-Host "> Downloading $file"
        try { Invoke-WebRequest "$url/$file" -OutFile "$tmp\$file" -UseBasicParsing }
        catch { throw "Download failed. All releases: https://github.com/$repo/releases" }
        try { Invoke-WebRequest "$url/SHA256SUMS.txt" -OutFile "$tmp\SHA256SUMS.txt" -UseBasicParsing }
        catch { throw "Couldn't download SHA256SUMS.txt to check the file. Nothing was installed." }
        $line = Select-String -Path "$tmp\SHA256SUMS.txt" -Pattern " \*?$([regex]::Escape($file))$" | Select-Object -First 1
        $want = if ($line) { $line.Line.Split(' ')[0].ToLower() } else { '' }
        $have = (Get-FileHash "$tmp\$file" -Algorithm SHA256).Hash.ToLower()
        if (-not $want -or $want -ne $have) { throw 'Checksum mismatch: the download is damaged or was changed. Nothing was installed.' }
        Write-Host '> Checksum OK'

        Expand-Archive "$tmp\$file" -DestinationPath "$tmp\x" -Force
        $new = Join-Path $tmp 'x\photoloft-windows-x86_64'
        if (-not (Test-Path "$new\photoloft.exe")) { throw 'The download has no photoloft.exe inside.' }
        New-Item -ItemType Directory -Force -Path $dir | Out-Null
        # An open app locks its .exe, but it can be renamed: move it aside, then copy.
        Get-ChildItem $dir -Filter '*.old' | Remove-Item -Force -ErrorAction SilentlyContinue
        if (Test-Path $exe) { Rename-Item $exe "photoloft.exe.$([guid]::NewGuid().ToString('N')).old" }
        Copy-Item "$new\*" $dir -Recurse -Force
        Unblock-File $exe -ErrorAction SilentlyContinue
    } finally {
        Remove-Item -Recurse -Force $tmp -ErrorAction SilentlyContinue
    }

    $icon = Join-Path $dir 'photoloft.ico'
    try { Invoke-WebRequest 'https://photoloft.pages.dev/photoloft.ico' -OutFile $icon -UseBasicParsing } catch { }
    $link = (New-Object -ComObject WScript.Shell).CreateShortcut((Join-Path ([Environment]::GetFolderPath('Programs')) 'Photoloft.lnk'))
    $link.TargetPath = $exe
    $link.WorkingDirectory = $dir
    if (Test-Path $icon) { $link.IconLocation = $icon }
    $link.Description = 'Photoloft photo organizer'
    $link.Save()

    Write-Host "> Installed $exe"
    Write-Host '  Open "Photoloft" from the Start menu.'
}
