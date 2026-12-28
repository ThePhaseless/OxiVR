# Licencje

Kod OxiVR jest na licencji MIT, opisanej w pliku [LICENSE](https://github.com/ThePhaseless/OxiVR/blob/main/LICENSE). Instalator zawiera też cudze pliki i kod. Ten dokument mówi, co to jest i na jakich warunkach wolno tego używać.

## Pliki Windows App SDK

**Te pliki nie są na licencji MIT.** Okno OxiVR używa kontrolek WinUI 3 firmy Microsoft. Instalator kładzie ich 34 pliki obok `oxivr.exe`, bez zmian. Pochodzą z pakietu NuGet `Microsoft.WindowsAppSDK.Runtime` 2.6.4, a ich pełną listę z sumami SHA-256 zawiera [files.txt](https://github.com/ThePhaseless/OxiVR/blob/main/ci/windows-app-sdk/files.txt).

Obowiązują dla nich warunki Microsoftu. Po instalacji leżą obok `oxivr.exe` w folderze `Windows App SDK`:

- `license.txt`: umowa licencyjna Windows App SDK;
- `NOTICE.txt`: noty o cudzym kodzie w tych plikach.

Oba teksty też należą do Microsoftu i nie są na licencji MIT. W repozytorium są w folderze `ci/windows-app-sdk`.

Kto używa OxiVR albo przekazuje dalej jego instalator lub zainstalowane pliki, musi przyjąć warunki, które chronią te pliki i Microsoft co najmniej tak jak `license.txt`. Zainstalowane pliki przekazuj razem z oboma tekstami; w instalatorze już są. OxiVR nie jest produktem Microsoftu i Microsoft go nie poleca.

### Aktualizacja

Nowa wersja Windows App SDK to jedna zmiana w trzech plikach z tego samego pakietu: `files.txt`, `license.txt` i `NOTICE.txt`. Lista jest krótsza niż to, co SDK kładzie obok programu. Czy nadal wystarcza, sprawdzają testy `window::` w GitHub Actions, które działają tylko na plikach z listy. Gdy brakuje im pliku, dopisz go do listy z sumą, po sprawdzeniu, czy licencja pozwala go rozpowszechniać.

## Program ładujący OpenXR

`openxr_loader.dll` to niezmieniony plik z wydania 1.1.65 [OpenXR SDK](https://github.com/KhronosGroup/OpenXR-SDK-Source) grupy Khronos. Jest na licencji Apache-2.0 albo MIT, do wyboru. OxiVR rozpowszechnia go na licencji MIT.

- Copyright (c) 2017-2026 The Khronos Group Inc.
- Copyright (c) 2017-2019 Valve Corporation
- Copyright (c) 2017-2019 LunarG, Inc.
- Copyright (c) 2019-2021 Collabora, Ltd.
- Copyright (c) 2016 Oculus VR, LLC

Zawiera bibliotekę JsonCpp na licencji MIT:

- Copyright (c) 2007-2010 Baptiste Lepilleur and The JsonCpp Authors

## Inno Setup

Instalator `OxiVR-Setup.exe` i dezinstalator `unins000.exe` powstają w programie [Inno Setup](https://jrsoftware.org/isinfo.php) i zawierają jego kod. Wolno go używać do każdego celu, a noty w tych plikach muszą zostać. Całe warunki są w [licencji Inno Setup](https://jrsoftware.org/files/is/license.txt). Jasny i ciemny wygląd okien instalatora i dezinstalatora też pochodzi z Inno Setup. Nasza jest w nich tylko ikona.

- Copyright (C) 1997-2026 Jordan Russell. All rights reserved.
- Portions Copyright (C) 2000-2026 Martijn Laan. All rights reserved.

## Biblioteki wbudowane w programy

Programy OxiVR zawierają kod z tych bibliotek. Gdy licencji jest kilka do wyboru, OxiVR używa ich na licencji MIT.

| Biblioteka | Licencja | Prawa autorskie |
|---|---|---|
| windows-reactor i pozostałe pakiety `windows-*` 0.101 | MIT albo Apache-2.0 | Copyright (c) Microsoft Corporation. |
| minhook 0.9 | MIT | Copyright (c) 2025 Jakobzs |
| MinHook, wewnątrz pakietu minhook | BSD z dwoma warunkami | pełny tekst niżej |
| ash 0.38 | MIT albo Apache-2.0 | Copyright (c) 2016 ASH |
| openxr-sys 0.15 | MIT albo Apache-2.0 | Benjamin Saunders; definicje OpenXR: Copyright (c) 2017-2026 The Khronos Group Inc. |
| serde_core, serde_json, itoa, zmij | MIT albo Apache-2.0, a zmij tylko MIT | Erick Tryzelaar i David Tolnay |
| memchr | MIT albo Unlicense | Copyright (c) 2015 Andrew Gallant |
| tracing, tracing-core | MIT | Copyright (c) 2019 Tokio Contributors |
| pin-project-lite | MIT albo Apache-2.0 | autorzy pin-project-lite |
| log | MIT albo Apache-2.0 | Copyright (c) 2014 The Rust Project Developers |
| libc | MIT albo Apache-2.0 | Copyright (c) The Rust Project Developers |
| biblioteka standardowa Rusta | MIT albo Apache-2.0 | The Rust Project Contributors |

## Tekst licencji MIT

Dotyczy OxiVR (Copyright (c) 2026 ThePhaseless) i wszystkiego, co jest wyżej oznaczone jako MIT:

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

## Tekst licencji MinHook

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
