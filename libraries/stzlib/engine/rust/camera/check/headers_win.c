/* Prints the vtable slots and constants win.rs writes by hand, from the headers Zig ships:
   zig cc -target x86_64-windows-gnu headers_win.c -o headers_win.exe && headers_win.exe */
#define _WIN32_WINNT 0x0A00
#define WIN32_LEAN_AND_MEAN
#define COBJMACROS
#include <windows.h>
#include <objbase.h>
#include <mfapi.h>
#include <mfidl.h>
#include <mfreadwrite.h>
#include <strmif.h>
#include <stdio.h>
#include <stddef.h>
#define S(i,m) printf(#i "." #m " %d\n",(int)(offsetof(i##Vtbl,m)/sizeof(void*)))
#define V(x) printf(#x " 0x%x\n",(unsigned)(x))
int main(){S(IMFAttributes,GetUINT32);S(IMFAttributes,GetUINT64);S(IMFAttributes,GetAllocatedString);S(IMFAttributes,SetUINT32);S(IMFAttributes,SetGUID);
S(IMFMediaType,GetUINT32);S(IMFSample,GetUINT64);S(IMFActivate,ActivateObject);S(IMFActivate,GetAllocatedString);S(IMFMediaSource,Shutdown);S(IMFSourceReader,GetNativeMediaType);S(IMFSourceReader,GetCurrentMediaType);S(IMFSourceReader,SetCurrentMediaType);S(IMFSourceReader,ReadSample);
S(IMFSample,ConvertToContiguousBuffer);S(IMFMediaBuffer,Lock);S(IMFMediaBuffer,Unlock);S(IAMCameraControl,GetRange);S(IAMCameraControl,Set);S(IAMCameraControl,Get);S(IAMVideoProcAmp,GetRange);S(IAMVideoProcAmp,Set);S(IAMVideoProcAmp,Get);S(IUnknown,QueryInterface);S(IUnknown,Release);
V(MF_VERSION);V(MFSTARTUP_LITE);V(MF_SOURCE_READERF_ERROR);V(MF_SOURCE_READERF_ENDOFSTREAM);V(MF_SOURCE_READERF_CURRENTMEDIATYPECHANGED);V(COINIT_MULTITHREADED);return 0;}
