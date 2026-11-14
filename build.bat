@echo off
chcp 65001 >nul
setlocal
cd /d "%~dp0"
echo [1/2] UI をビルドしています...
if not exist "ui\node_modules\.bin\vite.cmd" (
  call npm --prefix ui ci || goto :fail
)
call npm --prefix ui run build || goto :fail
echo [2/2] acm.exe をビルドしています...
rem 配布する exe にビルドした人のフォルダー名が残らないよう、パスを置き換える
set "ACM_ROOT=%~dp0"
rem 空白を含むパスでも 1 つの引数として渡すため、TOML のリテラル文字列で指定する
set "ACM_ROOT=%ACM_ROOT:~0,-1%"
cargo build --release -p acm-app --config "build.rustflags=['--remap-path-prefix=%USERPROFILE%=~', '--remap-path-prefix=%ACM_ROOT%=.']" || goto :fail
echo.
echo できました: target\release\acm.exe
pause
exit /b 0
:fail
echo.
echo ビルドに失敗しました。上のメッセージを確認してください。
pause
exit /b 1
