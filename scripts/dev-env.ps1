# Sets up PATH for building grim in this shell (Rust + WinLibs gcc + LLVM/libclang + CMake).
# Dot-source it:  . .\scripts\dev-env.ps1
$cargo = Join-Path $env:USERPROFILE ".cargo\bin"
$winget = Join-Path $env:LOCALAPPDATA "Microsoft\WinGet\Packages"
$mingw = Get-ChildItem $winget -Directory -Filter "BrechtSanders.WinLibs*" -ErrorAction SilentlyContinue |
    ForEach-Object { Join-Path $_.FullName "mingw64\bin" } |
    Where-Object { Test-Path (Join-Path $_ "g++.exe") } |
    Select-Object -First 1

$paths = @($cargo)
if ($mingw) { $paths += $mingw }
foreach ($p in @("C:\Program Files\CMake\bin", "C:\Program Files\LLVM\bin", (Join-Path $env:LOCALAPPDATA "Microsoft\WinGet\Links"))) {
    if (Test-Path $p) { $paths += $p }
}
$env:Path = ($paths -join ";") + ";" + $env:Path

# bindgen (used by whisper-rs-sys) needs libclang.
if (Test-Path "C:\Program Files\LLVM\bin\libclang.dll") {
    $env:LIBCLANG_PATH = "C:\Program Files\LLVM\bin"
}

# Give clang the MinGW headers so bindgen can parse whisper.h for the GNU target.
if ($mingw) {
    $mingwRoot = Split-Path $mingw -Parent
    $gccInclude = Get-ChildItem (Join-Path $mingwRoot "lib\gcc\x86_64-w64-mingw32") -Directory -ErrorAction SilentlyContinue |
        Sort-Object Name -Descending | Select-Object -First 1
    $argsList = @("--target=x86_64-w64-mingw32", "-isystem", (Join-Path $mingwRoot "x86_64-w64-mingw32\include"))
    if ($gccInclude) { $argsList += @("-isystem", (Join-Path $gccInclude.FullName "include")) }
    $env:BINDGEN_EXTRA_CLANG_ARGS = ($argsList -join " ")
    $env:CMAKE_GENERATOR = "MinGW Makefiles"
}
