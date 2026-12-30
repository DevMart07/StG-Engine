#include <windows.h>
#include "project_path.h"
#include <cstdio>
#include <cstdint>
#include <cwctype>
#include <string>
#include <vector>
#include <fstream>
#include <filesystem>

int recover_telemetry(const std::wstring& directory, DWORD pid, uint64_t frequency);

namespace {
uint64_t filetime(FILETIME t) { return (uint64_t(t.dwHighDateTime) << 32) | t.dwLowDateTime; }
bool number(const wchar_t* s, uint64_t& n) {
    if (!s || !*s) return false;
    n=0;
    for (; *s; ++s) {
        if (*s<L'0' || *s>L'9' || n > (UINT64_MAX-9)/10) return false;
        n=n*10+(*s-L'0');
    }
    return n!=0;
}
BOOL WINAPI ignore_control(DWORD) { return TRUE; }
bool close_console_process(DWORD pid) {
    FreeConsole();
    if (!AttachConsole(pid)) return false;
    DWORD ids[16]{};
    DWORD count=GetConsoleProcessList(ids,16);
    bool found=false, safe=count>0 && count<=2;
    for (DWORD i=0;i<count && i<16;++i) {
        if (ids[i]==pid) found=true;
        else if (ids[i]!=GetCurrentProcessId()) safe=false;
    }
    if (!safe || !found) { FreeConsole(); SetLastError(ERROR_INVALID_DATA); return false; }
    SetConsoleCtrlHandler(ignore_control,TRUE);
    BOOL ok=GenerateConsoleCtrlEvent(CTRL_C_EVENT,0);
    DWORD error=GetLastError();
    if (ok) Sleep(250);
    FreeConsole();
    SetLastError(error);
    return ok!=FALSE;
}
std::wstring fullpath(const std::wstring& path) {
    wchar_t result[32768]{};
    DWORD n=GetFullPathNameW(path.c_str(),32768,result,nullptr);
    return n && n<32768 ? std::wstring(result,n) : L"";
}
bool same_executable(HANDLE h, const std::wstring& expected) {
    wchar_t path[32768]{}; DWORD size=32768;
    return QueryFullProcessImageNameW(h,0,path,&size) &&
        _wcsicmp(fullpath(path).c_str(),fullpath(expected).c_str())==0;
}
}
int wmain(int argc, wchar_t** argv) {
    const std::wstring pm_path=std::wstring(VISE_PERF_ROOT)+L"/tools/PresentMon-2.5.1-x64.exe";
    if (argc==5 && std::wstring(argv[1])==L"--recover") {
        uint64_t pid=0, freq=0;
        if (!number(argv[3],pid) || pid>MAXDWORD || !number(argv[4],freq) || freq>INT64_MAX) return 2;
        const auto dir=fullpath(argv[2]);
        const auto prefix=fullpath(std::wstring(VISE_PERF_ROOT)+L"/telemetry")+L"\\session-";
        const auto test=fullpath(std::wstring(VISE_PERF_ROOT)+L"/validation")+L"\\spool-test-";
        const auto allowed=[&](const std::wstring& p) {
            return dir.size()>p.size() && !_wcsnicmp(dir.c_str(),p.c_str(),p.size()) &&
                dir.find(L'\\',p.size())==std::wstring::npos;
        };
        if (!allowed(prefix) && !allowed(test)) return 2;
        return recover_telemetry(dir,(DWORD)pid,freq);
    }
    // Recovery mode only accepts the exact PresentMon executable and creation time.
    if (argc==4 && std::wstring(argv[1])==L"--close-pid") {
        uint64_t pid=0, expected=0;
        if (!number(argv[2],pid) || pid>MAXDWORD || !number(argv[3],expected)) return 2;
        HANDLE h=OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION|SYNCHRONIZE,FALSE,(DWORD)pid);
        FILETIME c{},e{},k{},u{};
        bool valid=h && same_executable(h,pm_path) && GetProcessTimes(h,&c,&e,&k,&u) && filetime(c)==expected;
        if (!valid) { if(h) CloseHandle(h); return 3; }
        bool ok=close_console_process((DWORD)pid);
        DWORD wait=ok?WaitForSingleObject(h,30000):WAIT_FAILED;
        CloseHandle(h); return ok && wait==WAIT_OBJECT_0 ? 0 : 4;
    }
    if (argc!=6 || std::wstring(argv[1])!=L"--capture") return 2;
    uint64_t pid64=0, creation=0;
    if (!number(argv[2],pid64) || pid64>MAXDWORD || !number(argv[3],creation)) return 2;
    DWORD pid=(DWORD)pid64;
    std::wstring dir=fullpath(argv[4]), trace=argv[5];
    std::wstring prefix=fullpath(std::wstring(VISE_PERF_ROOT)+L"/telemetry")+L"\\session-";
    if (dir.size()<=prefix.size() || _wcsnicmp(dir.c_str(),prefix.c_str(),prefix.size()) ||
        dir.find(L'\\',prefix.size())!=std::wstring::npos || trace.size()!=41 || trace.substr(0,9)!=L"VisePerf_") return 2;
    for(size_t i=9;i<trace.size();++i) if(!iswxdigit(trace[i])) return 2;
    std::ofstream log(dir+L"/controller.log",std::ios::app);
    auto note=[&](const char* text) { log << text << " error=" << GetLastError() << "\n"; log.flush(); };
    HANDLE game=OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION|SYNCHRONIZE,FALSE,pid);
    FILETIME c{},e{},k{},u{};
    if (!game || !GetProcessTimes(game,&c,&e,&k,&u) || filetime(c)!=creation || !(same_executable(game,L"C:/GTAVI/StG/releases/StG-Engine-0.1.0-dev.3/stg-engine.exe") || same_executable(game,L"C:/GTAVI/StG/releases/StG-Engine-0.1.0-dev.3/vodka.exe"))) {
        note("Target identity check failed"); if(game) CloseHandle(game); return 3;
    }
    // Each capture owns a unique event. No global session stops or process searches.
    const std::wstring stop_name = L"Local\\StG-CaptureStop-" + std::to_wstring(pid) + L"-" +
        std::to_wstring(creation) + L"-" + trace;
    HANDLE stop = OpenEventW(SYNCHRONIZE, FALSE, stop_name.c_str());
    if (!stop) {
        note("Capture stop event unavailable");
        CloseHandle(game); return 4;
    }
    SECURITY_ATTRIBUTES sa{sizeof(sa),nullptr,TRUE};
    HANDLE out=CreateFileW((dir+L"/presentmon.csv.pending").c_str(),GENERIC_WRITE,FILE_SHARE_READ,&sa,CREATE_NEW,FILE_ATTRIBUTE_NORMAL,nullptr);
    HANDLE err=CreateFileW((dir+L"/presentmon-stderr.log").c_str(),GENERIC_WRITE,FILE_SHARE_READ,&sa,CREATE_NEW,FILE_ATTRIBUTE_NORMAL,nullptr);
    if(out==INVALID_HANDLE_VALUE || err==INVALID_HANDLE_VALUE) {
        note("Output creation failed");
        if(out!=INVALID_HANDLE_VALUE) CloseHandle(out);
        if(err!=INVALID_HANDLE_VALUE) CloseHandle(err);
        CloseHandle(stop); CloseHandle(game);
        return 4;
    }
    std::wstring cmd=L"\""+pm_path+L"\" --process_id "+std::to_wstring(pid)+L" --session_name "+trace+
        L" --v1_metrics --qpc_time --terminate_on_proc_exit --no_track_input --output_stdout";
    const auto cwd_utf8 = std::filesystem::path(dir).u8string();
    const auto cmd_utf8 = std::filesystem::path(cmd).u8string();
    log << "WorkingDirectory=" << reinterpret_cast<const char*>(cwd_utf8.c_str()) << "\n"
        << "CommandLine=" << reinterpret_cast<const char*>(cmd_utf8.c_str()) << "\n"
        << "CsvStream=presentmon.csv.pending\n";
    log.flush();
    STARTUPINFOW si{}; si.cb=sizeof(si); si.dwFlags=STARTF_USESHOWWINDOW|STARTF_USESTDHANDLES;
    si.wShowWindow=SW_HIDE; si.hStdOutput=out; si.hStdError=err; si.hStdInput=GetStdHandle(STD_INPUT_HANDLE);
    PROCESS_INFORMATION pi{};
    BOOL started=CreateProcessW(pm_path.c_str(),cmd.data(),nullptr,nullptr,TRUE,CREATE_NEW_CONSOLE,nullptr,dir.c_str(),&si,&pi);
    CloseHandle(out); CloseHandle(err);
    if(!started) { note("PresentMon launch failed"); CloseHandle(stop); CloseHandle(game); return 5; }
    CloseHandle(pi.hThread);
    log << "PresentMonPid=" << pi.dwProcessId << "\n"; log.flush();
    HANDLE waiters[3]={game,pi.hProcess,stop};
    DWORD result=WaitForMultipleObjects(3,waiters,FALSE,INFINITE);
    if(result==WAIT_OBJECT_0 || result==WAIT_OBJECT_0+2) {
        log << (result==WAIT_OBJECT_0 ? "Game exited" : "Route finished")
            << "; requesting PresentMon console shutdown.\n"; log.flush();
        if(!close_console_process(pi.dwProcessId)) note("Console shutdown request failed");
    } else if(result!=WAIT_OBJECT_0+1) note("Wait failed");
    DWORD wait=WaitForSingleObject(pi.hProcess,30000);
    if(wait!=WAIT_OBJECT_0) {
        note("PresentMon output preserved; timed out without forced termination");
        CloseHandle(stop); CloseHandle(pi.hProcess); CloseHandle(game);
        return 7;
    }
    DWORD code=1; GetExitCodeProcess(pi.hProcess,&code);
    log << "PresentMonExitCode=" << code << "\n"; log.flush();
    CloseHandle(stop); CloseHandle(pi.hProcess); CloseHandle(game);
    return (int)code;
}
