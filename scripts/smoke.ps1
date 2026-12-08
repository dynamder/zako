$ErrorActionPreference = "Stop"
$OutputEncoding = [Console]::OutputEncoding = [Text.Encoding]::UTF8
Set-Location (Join-Path $PSScriptRoot "..")

Write-Host "== build =="
cargo build --offline -p zako

Write-Host "== rust + end-to-end tests =="
cargo test --workspace --offline

Write-Host "== scheme core tests =="
target\debug\zako.exe --batch lisp\tests\core-test.scm
target\debug\zako.exe --batch lisp\tests\scm-test.scm

Write-Host "== key replay smoke =="
$typing = (& target\debug\zako.exe --keys lisp\tests\keys\typing.zkeys --dump-buffer) -join "`n"
if ($typing.TrimEnd() -ne "ello 你好!") {
    throw "typing scenario mismatch: '$typing'"
}

$undo = (& target\debug\zako.exe --keys lisp\tests\keys\undo.zkeys --dump-buffer) -join "`n"
if ($undo.TrimEnd() -ne "") {
    throw "undo scenario mismatch: '$undo'"
}

Write-Host "smoke ok"
