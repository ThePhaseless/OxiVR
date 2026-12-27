# Gry nieobsługiwane

OxiVR działa tylko wtedy, gdy jego biblioteka może wejść do uruchamianej gry. Niektóre gry na to nie pozwalają, na przykład te z ochroną przed oszustami. Ta lista mówi, których gier na razie nie warto próbować.

OxiVR nigdy nie omija zabezpieczeń gry.

## Lista

Na razie lista jest pusta.

| Gra | Wersja | Co się dzieje | Data | Dowód |
|---|---|---|---|---|

## Kiedy gra trafia na listę

Muszą być spełnione wszystkie trzy warunki:

1. Gra uruchamiana przez OxiVR nie startuje albo sama się zamyka, i to na dwóch różnych komputerach.
2. Ta sama gra uruchamia się normalnie na oprogramowaniu Mety.
3. Dziennik OxiVR pokazuje, że nie udało się wejść do gry albo że gra skończyła się zaraz po jego wejściu. Dowodem jest też komunikat samej gry.

Gra znika z listy, gdy jej nowsza wersja działa z OxiVR.

## Co robi program

OxiVR nie czyta tej listy i nie sprawdza nazw gier. Każdą grę próbuje uruchomić tak samo. Gdy nie może do niej wejść, mówi o tym na karcie gry w oknie, a przyczynę zapisuje w dzienniku. Gra uruchomiona z biblioteki SteamVR nie ma otwartej karty, więc zamiast niej pojawia się komunikat na pulpicie.

- Jeśli OxiVR nie wejdzie do pierwszego programu gry, gra się nie uruchamia. Karta albo komunikat podaje przyczynę.
- Jeśli wejdzie do małego programu startowego, a do właściwej gry już nie, gra działa dalej bez OxiVR. Karta albo komunikat mówi o tym od razu. Okno gry można zamknąć, a z karty można ją też zabić.
- Gra może też przyjąć OxiVR i zamknąć się sama, zanim pokaże pierwszy obraz w goglach. Karta pokazuje wtedy błąd, krok, na którym gra się zatrzymała, i koniec dziennika. Wyjątkiem jest gra, która miała okno i skończyła się z kodem 0: OxiVR uznaje, że zamknął ją gracz.
- Taka sama gra uruchomiona z biblioteki SteamVR nie daje komunikatu. Zostaje tylko kod zakończenia w dzienniku.

To samo widać, gdy podmianę blokuje program antywirusowy. Wtedy winna nie jest gra i nie trafia ona na listę.

## Jak zgłosić grę

Otwórz zgłoszenie w repozytorium OxiVR na GitHubie. Podaj nazwę i wersję gry, opisz, co się dzieje, i dołącz dzienniki z folderu `%LOCALAPPDATA%\OxiVR\logs`. Przejrzyj je przed wysłaniem, bo zawierają ścieżki z twojego komputera.
