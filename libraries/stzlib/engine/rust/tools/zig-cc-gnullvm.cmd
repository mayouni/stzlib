@echo off
rem zig-cc-gnullvm.cmd -- the linker of the engine's C++-backed crates, for rustc's target x86_64-pc-windows-gnullvm
rem (RUSTPORT-CPP-01, ruled (a); the recipe is engine/rust/CPP-TARGET.md).
rem
rem That target links through a clang driver over mingw-w64's UCRT with lld; `zig cc -target x86_64-windows-gnu` is
rem one, and it links zig's own libc++, libc++abi and libunwind when asked (-lc++, -lunwind), so the C++ zig c++
rem compiled and the Rust objects share ONE C runtime. The CPU is x86-64-v2, the CPU every group is built for
rem (.cargo/config.toml, SUBSTRATE-CPU-01), so the runtime zig builds for the link is built for it too.
rem
rem Three arguments are rewritten:
rem   -Wl,-O1         GNU ld's optimisation level, which zig's lld reports as deprecated and ignores: dropped;
rem   -Wl,<file>.def  rustc names a cdylib's exports in a module definition file, which zig cc refuses as a linker
rem                   argument ("unsupported linker arg"); zig takes the same file as an input, so the -Wl, is dropped;
rem   -lmsvcrt        Rust's libc crate names msvcrt on both mingw targets; on gnullvm it stands for the C runtime, which
rem                   zig links itself as the UCRT, and zig has no library of that name, so it is dropped -- the one C
rem                   runtime of the DLL is the UCRT.
rem Every argument goes to zig through a response file of this script's own (cmd's variables hold 8,191 characters; a
rem link line can pass that), with its backslashes made slashes, which zig reads as the same path. When rustc's own
rem line passes about 6,000 characters it hands the linker a response file instead (@<file>: one argument a line, a
rem backslash and a space each escaped by a backslash); its arguments are read, unescaped and rewritten the same way.
rem
rem Passed per build, never in a global config:
rem   CARGO_TARGET_X86_64_PC_WINDOWS_GNULLVM_LINKER=<this file>
rem The zig used: the one STZ_ZIG names, or zig on the PATH. The exit code is zig's.
setlocal DisableDelayedExpansion
rem The same bytes on every build (RUST-REPRO-TIMESTAMP-01): zig's lld writes this as the link time; zig cc refuses
rem -Wl,--no-insert-timestamp, which the gnu target uses (.cargo/config.toml).
set "SOURCE_DATE_EPOCH=0"
set "ZIG=zig"
if defined STZ_ZIG set "ZIG=%STZ_ZIG%"
rem Links started in the same second draw the same %RANDOM% (ZIGCC-RANDOM-01), so a name is taken by making its folder:
rem mkdir fails for the second link, which draws again. A folder that can never be made ends the link with a message.
set "TRIES=0"
:draw
set /a TRIES+=1
if %TRIES% gtr 500 (
  echo zig-cc-gnullvm: no folder can be made in "%TEMP%" 1>&2
  exit /b 1
)
set "OWN=%TEMP%\zig-cc-gnullvm-%RANDOM%%RANDOM%"
mkdir "%OWN%" 2>nul || goto draw
set "RSP=%OWN%\link.rsp"
type nul > "%RSP%"
:next
if "%~1"=="" goto link
set "A=%~1"
if "%A:~0,1%"=="@" (
  for /f "usebackq eol=| delims=" %%L in ("%A:~1%") do (
    set "A=%%L"
    call :unescape
  )
) else (
  call :emit
)
shift
goto next
:link
"%ZIG%" cc -target x86_64-windows-gnu -mcpu=x86_64_v2 "@%RSP%"
set "RC=%ERRORLEVEL%"
rd /s /q "%OWN%" 2>nul
exit /b %RC%

rem one line of rustc's response file: an escaped backslash is a slash, an escaped space a space
:unescape
set "A=%A:\\=/%"
set "A=%A:\ = %"
:emit
if /i "%A%"=="-lmsvcrt" goto :eof
if "%A%"=="-Wl,-O1" goto :eof
set "A=%A:\=/%"
if /i "%A:~-4%"==".def" if "%A:~0,4%"=="-Wl," set "A=%A:~4%"
>>"%RSP%" echo "%A%"
goto :eof
