param([Parameter(Mandatory)][string]$OutputDirectory)
$ErrorActionPreference = 'Stop'
$project = Join-Path $PSScriptRoot 'CpuTemperatureProbe.csproj'
$options = @('-r', 'win-x64', '-p:SelfContained=true', '-p:PublishSingleFile=true')
$lockFile = Join-Path $PSScriptRoot 'packages.release.lock.json'
$OutputDirectory = [IO.Path]::GetFullPath($OutputDirectory)
Push-Location $PSScriptRoot
try {
dotnet restore $project --locked-mode --lock-file-path $lockFile @options
if ($LASTEXITCODE) { throw 'CPU probe restore failed' }
dotnet publish $project -c Release --no-restore @options -o $OutputDirectory `
    -p:IncludeNativeLibrariesForSelfExtract=true -p:EnableCompressionInSingleFile=true `
    -p:DebugType=None -p:DebugSymbols=false
if ($LASTEXITCODE) { throw 'CPU probe build failed' }
& (Join-Path $OutputDirectory 'CpuTemperatureProbe.exe') --self-test
if ($LASTEXITCODE) { throw 'CPU probe self-test failed' }
} finally { Pop-Location }
