#pragma once
#ifdef VISE_DIAGNOSTICS_TEST_HOST
#include "project_path.h"
#else
#include <string>
static std::wstring portable_dir() {
    wchar_t file[32768];
    const auto len=GetModuleFileNameW(nullptr,file,32768);
    if(!len || len>=32768) return {};
    std::wstring path(file,len);
    return path.substr(0,path.find_last_of(L"\\/"));
}
#ifdef STG_ASI
const std::wstring stg_root = portable_dir() + L"\\diagnostics";
const std::wstring disabled_file = stg_root + L"\\disable.flag", gpu_disabled_file = stg_root + L"\\disable-gpu.flag", output_path = stg_root + L"\\telemetry";
const auto disable_path = disabled_file.c_str();
const auto disable_gpu_path = gpu_disabled_file.c_str();
const auto output_dir = output_path.c_str();
#define VISE_PERF_ROOT stg_root.c_str()
#else
#define VISE_PERF_ROOT portable_dir()
#endif
#endif
