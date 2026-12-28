# Licenses

The code of OxiVR is under the MIT license, given in the file [LICENSE](https://github.com/ThePhaseless/OxiVR/blob/main/LICENSE). The installer also contains files and code of others. This document says what they are and on what terms they may be used.

## Windows App SDK files

**These files are not under the MIT license.** The OxiVR window uses the WinUI 3 controls by Microsoft. The installer puts 34 of their files next to `oxivr.exe`, unchanged. They come from the NuGet package `Microsoft.WindowsAppSDK.Runtime` 2.6.4, and [files.txt](https://github.com/ThePhaseless/OxiVR/blob/main/ci/windows-app-sdk/files.txt) has the full list with SHA-256 sums.

Microsoft's terms apply to them. After installation they are next to `oxivr.exe`, in the folder `Windows App SDK`:

- `license.txt`: the license agreement of the Windows App SDK;
- `NOTICE.txt`: notices about third-party code in these files.

Both texts also belong to Microsoft and are not under the MIT license. In the repository they are in the folder `ci/windows-app-sdk`.

Anyone who uses OxiVR, or passes on its installer or the installed files, must accept terms that protect these files and Microsoft at least as much as `license.txt` does. Pass on the installed files together with both texts; the installer already contains them. OxiVR is not a Microsoft product and Microsoft does not endorse it.

### Updating

A new version of the Windows App SDK is one change to three files from the same package: `files.txt`, `license.txt` and `NOTICE.txt`. The list is shorter than what the SDK puts next to a program. The `window::` tests in GitHub Actions, which run only on the files from the list, check whether it is still enough. When they miss a file, add it to the list with its sum, after checking that the license allows distributing it.

## OpenXR loader

`openxr_loader.dll` is an unchanged file from release 1.1.65 of the [OpenXR SDK](https://github.com/KhronosGroup/OpenXR-SDK-Source) by the Khronos Group. It is under the Apache-2.0 or the MIT license, at your choice. OxiVR distributes it under the MIT license.

- Copyright (c) 2017-2026 The Khronos Group Inc.
- Copyright (c) 2017-2019 Valve Corporation
- Copyright (c) 2017-2019 LunarG, Inc.
- Copyright (c) 2019-2021 Collabora, Ltd.
- Copyright (c) 2016 Oculus VR, LLC

It contains the JsonCpp library under the MIT license:

- Copyright (c) 2007-2010 Baptiste Lepilleur and The JsonCpp Authors

## Inno Setup

The installer `OxiVR-Setup.exe` and the uninstaller `unins000.exe` are made with [Inno Setup](https://jrsoftware.org/isinfo.php) and contain its code. It may be used for any purpose, and the notices in these files must stay. The full terms are in the [Inno Setup license](https://jrsoftware.org/files/is/license.txt). The light and dark look of the installer's and uninstaller's windows also comes from Inno Setup. Only the icon in them is ours.

- Copyright (C) 1997-2026 Jordan Russell. All rights reserved.
- Portions Copyright (C) 2000-2026 Martijn Laan. All rights reserved.

## Libraries built into the programs

The programs of OxiVR contain code from these libraries. Where there is a choice of licenses, OxiVR uses them under the MIT license.

| Library | License | Copyright |
|---|---|---|
| windows-reactor and the other `windows-*` 0.101 packages | MIT or Apache-2.0 | Copyright (c) Microsoft Corporation. |
| minhook 0.9 | MIT | Copyright (c) 2025 Jakobzs |
| MinHook, inside the minhook package | BSD with two clauses | full text below |
| ash 0.38 | MIT or Apache-2.0 | Copyright (c) 2016 ASH |
| openxr-sys 0.15 | MIT or Apache-2.0 | Benjamin Saunders; OpenXR definitions: Copyright (c) 2017-2026 The Khronos Group Inc. |
| serde_core, serde_json, itoa, zmij | MIT or Apache-2.0, zmij only MIT | Erick Tryzelaar and David Tolnay |
| memchr | MIT or Unlicense | Copyright (c) 2015 Andrew Gallant |
| tracing, tracing-core | MIT | Copyright (c) 2019 Tokio Contributors |
| pin-project-lite | MIT or Apache-2.0 | the authors of pin-project-lite |
| log | MIT or Apache-2.0 | Copyright (c) 2014 The Rust Project Developers |
| libc | MIT or Apache-2.0 | Copyright (c) The Rust Project Developers |
| the Rust standard library | MIT or Apache-2.0 | The Rust Project Contributors |

## Text of the MIT license

It applies to OxiVR (Copyright (c) 2026 ThePhaseless) and to everything marked as MIT above:

```text
Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the "Software"), to deal
in the Software without restriction, including without limitation the rights
to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all
copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
SOFTWARE.
```

## Text of the MinHook license

```text
MinHook - The Minimalistic API Hooking Library for x64/x86
Copyright (C) 2009-2017 Tsuda Kageyu.
All rights reserved.

Redistribution and use in source and binary forms, with or without
modification, are permitted provided that the following conditions
are met:

 1. Redistributions of source code must retain the above copyright
    notice, this list of conditions and the following disclaimer.
 2. Redistributions in binary form must reproduce the above copyright
    notice, this list of conditions and the following disclaimer in the
    documentation and/or other materials provided with the distribution.

THIS SOFTWARE IS PROVIDED BY THE COPYRIGHT HOLDERS AND CONTRIBUTORS
"AS IS" AND ANY EXPRESS OR IMPLIED WARRANTIES, INCLUDING, BUT NOT LIMITED
TO, THE IMPLIED WARRANTIES OF MERCHANTABILITY AND FITNESS FOR A
PARTICULAR PURPOSE ARE DISCLAIMED. IN NO EVENT SHALL THE COPYRIGHT HOLDER
OR CONTRIBUTORS BE LIABLE FOR ANY DIRECT, INDIRECT, INCIDENTAL, SPECIAL,
EXEMPLARY, OR CONSEQUENTIAL DAMAGES (INCLUDING, BUT NOT LIMITED TO,
PROCUREMENT OF SUBSTITUTE GOODS OR SERVICES; LOSS OF USE, DATA, OR
PROFITS; OR BUSINESS INTERRUPTION) HOWEVER CAUSED AND ON ANY THEORY OF
LIABILITY, WHETHER IN CONTRACT, STRICT LIABILITY, OR TORT (INCLUDING
NEGLIGENCE OR OTHERWISE) ARISING IN ANY WAY OUT OF THE USE OF THIS
SOFTWARE, EVEN IF ADVISED OF THE POSSIBILITY OF SUCH DAMAGE.

================================================================================
Portions of this software are Copyright (c) 2008-2009, Vyacheslav Patkov.
================================================================================
Hacker Disassembler Engine 32 C
Copyright (c) 2008-2009, Vyacheslav Patkov.
All rights reserved.

Redistribution and use in source and binary forms, with or without
modification, are permitted provided that the following conditions
are met:

 1. Redistributions of source code must retain the above copyright
    notice, this list of conditions and the following disclaimer.
 2. Redistributions in binary form must reproduce the above copyright
    notice, this list of conditions and the following disclaimer in the
    documentation and/or other materials provided with the distribution.

THIS SOFTWARE IS PROVIDED BY THE COPYRIGHT HOLDERS AND CONTRIBUTORS
"AS IS" AND ANY EXPRESS OR IMPLIED WARRANTIES, INCLUDING, BUT NOT LIMITED
TO, THE IMPLIED WARRANTIES OF MERCHANTABILITY AND FITNESS FOR A
PARTICULAR PURPOSE ARE DISCLAIMED. IN NO EVENT SHALL THE REGENTS OR
CONTRIBUTORS BE LIABLE FOR ANY DIRECT, INDIRECT, INCIDENTAL, SPECIAL,
EXEMPLARY, OR CONSEQUENTIAL DAMAGES (INCLUDING, BUT NOT LIMITED TO,
PROCUREMENT OF SUBSTITUTE GOODS OR SERVICES; LOSS OF USE, DATA, OR
PROFITS; OR BUSINESS INTERRUPTION) HOWEVER CAUSED AND ON ANY THEORY OF
LIABILITY, WHETHER IN CONTRACT, STRICT LIABILITY, OR TORT (INCLUDING
NEGLIGENCE OR OTHERWISE) ARISING IN ANY WAY OUT OF THE USE OF THIS
SOFTWARE, EVEN IF ADVISED OF THE POSSIBILITY OF SUCH DAMAGE.

-------------------------------------------------------------------------------
Hacker Disassembler Engine 64 C
Copyright (c) 2008-2009, Vyacheslav Patkov.
All rights reserved.

Redistribution and use in source and binary forms, with or without
modification, are permitted provided that the following conditions
are met:

 1. Redistributions of source code must retain the above copyright
    notice, this list of conditions and the following disclaimer.
 2. Redistributions in binary form must reproduce the above copyright
    notice, this list of conditions and the following disclaimer in the
    documentation and/or other materials provided with the distribution.

THIS SOFTWARE IS PROVIDED BY THE COPYRIGHT HOLDERS AND CONTRIBUTORS
"AS IS" AND ANY EXPRESS OR IMPLIED WARRANTIES, INCLUDING, BUT NOT LIMITED
TO, THE IMPLIED WARRANTIES OF MERCHANTABILITY AND FITNESS FOR A
PARTICULAR PURPOSE ARE DISCLAIMED. IN NO EVENT SHALL THE REGENTS OR
CONTRIBUTORS BE LIABLE FOR ANY DIRECT, INDIRECT, INCIDENTAL, SPECIAL,
EXEMPLARY, OR CONSEQUENTIAL DAMAGES (INCLUDING, BUT NOT LIMITED TO,
PROCUREMENT OF SUBSTITUTE GOODS OR SERVICES; LOSS OF USE, DATA, OR
PROFITS; OR BUSINESS INTERRUPTION) HOWEVER CAUSED AND ON ANY THEORY OF
LIABILITY, WHETHER IN CONTRACT, STRICT LIABILITY, OR TORT (INCLUDING
NEGLIGENCE OR OTHERWISE) ARISING IN ANY WAY OUT OF THE USE OF THIS
SOFTWARE, EVEN IF ADVISED OF THE POSSIBILITY OF SUCH DAMAGE.
```
