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

# bindgen (used by transcribe-cpp-sys) needs libclang.
if (Test-Path "C:\Program Files\LLVM\bin\libclang.dll") {
    $env:LIBCLANG_PATH = "C:\Program Files\LLVM\bin"
}

# Give clang the MinGW headers so bindgen can parse headers cleanly for the GNU target.
if ($mingw) {
    $mingwRoot = Split-Path $mingw -Parent
    $gccInclude = Get-ChildItem (Join-Path $mingwRoot "lib\gcc\x86_64-w64-mingw32") -Directory -ErrorAction SilentlyContinue |
        Sort-Object Name -Descending | Select-Object -First 1
    $argsList = @("--target=x86_64-w64-mingw32", "-isystem", (Join-Path $mingwRoot "x86_64-w64-mingw32\include"))
    if ($gccInclude) { $argsList += @("-isystem", (Join-Path $gccInclude.FullName "include")) }
    $env:BINDGEN_EXTRA_CLANG_ARGS = ($argsList -join " ")
    $env:CMAKE_GENERATOR = "MinGW Makefiles"
}

if (-not $env:VULKAN_SDK) {
    foreach ($vkRoot in @("C:\VulkanSDK", (Join-Path $env:USERPROFILE "VulkanSDK"))) {
        if (Test-Path $vkRoot) {
            $vkVer = Get-ChildItem $vkRoot -Directory -ErrorAction SilentlyContinue |
                Sort-Object Name -Descending | Select-Object -First 1 -ExpandProperty FullName
            if ($vkVer) {
                $env:VULKAN_SDK = $vkVer
                break
            }
        }
    }
}
if ($env:VULKAN_SDK -and (Test-Path (Join-Path $env:VULKAN_SDK "Bin"))) {
    $env:Path = (Join-Path $env:VULKAN_SDK "Bin") + ";" + $env:Path
}

# transcribe-cpp on MinGW outputs ggml*.a without a lib prefix; ensure lib*.a aliases exist in validated tcs prefixes.
$tcsRoot = Join-Path $env:LOCALAPPDATA "tcs"
if (Test-Path $tcsRoot) {
    foreach ($prefix in (Get-ChildItem $tcsRoot -Directory -ErrorAction SilentlyContinue)) {
        $libDir = Join-Path $prefix.FullName "lib"
        if ((Test-Path (Join-Path $libDir "transcribe-link.json")) -and (Test-Path $libDir)) {
            foreach ($f in @("ggml.a", "ggml-cpu.a", "ggml-vulkan.a", "ggml-base.a")) {
                $src = Join-Path $libDir $f
                $dst = Join-Path $libDir ("lib" + $f)
                if ((Test-Path $src) -and (-not (Test-Path $dst))) {
                    Copy-Item $src $dst -Force -ErrorAction SilentlyContinue
                }
            }
        }
    }
}
