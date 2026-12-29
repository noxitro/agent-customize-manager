@echo off
chcp 65001 >nul
setlocal
cd /d "%~dp0"
echo インストーラーを作ります。初回は 10 分ほどかかります...
node scripts\build-installer.mjs || goto :fail
echo.
echo できました。target\release\bundle\nsis の setup.exe をダブルクリックするとインストールできます。
pause
exit /b 0
:fail
echo.
echo ビルドに失敗しました。上のメッセージを確認してください。
pause
exit /b 1
