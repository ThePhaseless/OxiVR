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

OxiVR nie czyta tej listy i nie sprawdza nazw gier. Każdą grę próbuje uruchomić tak samo. Gdy nie może do niej wejść, pokazuje komunikat, a przyczynę zapisuje w dzienniku.

- Jeśli OxiVR nie wejdzie do pierwszego programu gry, gra się nie uruchamia.
- Jeśli wejdzie do małego programu startowego, a do właściwej gry już nie, gra działa dalej bez OxiVR. Jej okno można zamknąć.
- Gra może też przyjąć OxiVR i zamknąć się sama. Program nie odróżni tego od zwykłego końca gry, więc nie pokaże komunikatu. W dzienniku zostaje kod zakończenia gry.

Taki sam komunikat pojawia się, gdy podmianę blokuje program antywirusowy. Wtedy winna nie jest gra i nie trafia ona na listę.

## Jak zgłosić grę

Otwórz zgłoszenie w repozytorium OxiVR na GitHubie. Podaj nazwę i wersję gry, opisz, co się dzieje, i dołącz dzienniki z folderu `%LOCALAPPDATA%\OxiVR\logs`. Przejrzyj je przed wysłaniem, bo zawierają ścieżki z twojego komputera.
