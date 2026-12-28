@echo off
powershell -NoProfile -ExecutionPolicy Bypass -File "%~dp0ue_export_all.ps1" -UProject "%~1" -ApplyOnly
pause
