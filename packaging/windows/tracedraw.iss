; Inno Setup script for TraceDraw. Built by CI on windows-latest.
; Variables: /DVersion=x.y.z /DSrcDir=<dir with tracedraw.exe and tracedraw-cli.exe>
; /DArch=x86 for the 32-bit Windows build (i686-pc-windows-msvc, #1975);
; x86_64 when not given.

#ifndef Version
  #define Version "0.0.0"
#endif
#ifndef SrcDir
  #define SrcDir "..\..\target\release"
#endif
#ifndef Arch
  #define Arch "x86_64"
#endif

[Setup]
AppId={{8F3C2B71-4D5A-4E9B-A6C2-7B1E9F0D5A34}
AppName=方寸 Draw
AppVersion={#Version}
AppPublisher=方寸 Draw
AppCopyright=Copyright (c) 2026 Fangcun Draw contributors, based on TraceDraw
AppPublisherURL=https://github.com/mxl2498/fangcun-draw
DefaultDirName={autopf}\Fangcun Draw
DefaultGroupName=方寸 Draw
UninstallDisplayIcon={app}\tracedraw.exe
OutputDir=..\..\dist
OutputBaseFilename=tracedraw-{#Version}-windows-{#Arch}-setup
SetupIconFile=..\..\assets\icon\tracedraw.ico
Compression=lzma2
SolidCompression=yes
WizardStyle=modern
#if Arch == "x86"
; The 32-bit build installs on any Windows that runs 32-bit programs. On
; 64-bit Windows it first recommends the x86_64 setup (InitializeSetup
; below) and goes on when asked to: refusing showed only Windows's
; message that the program does not support this version of Windows.
ArchitecturesAllowed=x86compatible
#else
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
#endif
PrivilegesRequiredOverridesAllowed=dialog
; Close only TraceDraw's own programs that hold files to be replaced, not
; Explorer, which loads the thumbnail handler (that file is moved aside
; instead, see MoveAsideInUse below, #3816).
CloseApplicationsFilter=*.exe
; A TraceDraw still running when the setup starts (after Restart for an
; update, its window already closed while the program ends) has no window
; to be asked to close, so the quiet setup could not replace its files,
; undid its changes and closed without a word; ended by hand, the same
; setup installed at once (#3816). Programs that do not close when asked
; are now ended, as /FORCECLOSEAPPLICATIONS does.
CloseApplications=force
; The setup always writes a log (Setup Log <date> #<n>.txt in the user's
; Temp folder), also when an older TraceDraw starts it without /LOG: a
; quiet update that rolled back left nothing to say why (#3816).
SetupLogging=yes
ChangesAssociations=yes
ChangesEnvironment=yes
; The wizard runs in the system's language when Inno Setup has it, else
; in English. TraceDraw's own language is asked on the "TraceDraw's
; language" page below (System language first), not by Inno Setup's
; language dialog, which cannot offer System language.
ShowLanguageDialog=no

[Languages]
; The wizard's own language. These are the translations that ship with
; Inno Setup 6; the editor itself has more interface languages than this,
; all offered on the "TraceDraw's language" page. The six the editor has
; but Inno Setup does not ship (Arabic, Bengali, Hindi, Indonesian,
; Simplified and Traditional Chinese) run the wizard in English and need
; their .isl committed here; that is a follow-up.
Name: "english"; MessagesFile: "compiler:Default.isl"
Name: "brazilianportuguese"; MessagesFile: "compiler:Languages\BrazilianPortuguese.isl"
Name: "czech"; MessagesFile: "compiler:Languages\Czech.isl"
Name: "dutch"; MessagesFile: "compiler:Languages\Dutch.isl"
Name: "french"; MessagesFile: "compiler:Languages\French.isl"
Name: "german"; MessagesFile: "compiler:Languages\German.isl"
Name: "italian"; MessagesFile: "compiler:Languages\Italian.isl"
Name: "japanese"; MessagesFile: "compiler:Languages\Japanese.isl"
Name: "polish"; MessagesFile: "compiler:Languages\Polish.isl"
Name: "russian"; MessagesFile: "compiler:Languages\Russian.isl"
Name: "spanish"; MessagesFile: "compiler:Languages\Spanish.isl"
Name: "turkish"; MessagesFile: "compiler:Languages\Turkish.isl"

[CustomMessages]
; The 32-bit setup run on 64-bit Windows (InitializeSetup).
Use64Setup=This is the 32-bit Fangcun Draw for 32-bit Windows. Your Windows is 64-bit: the x86_64 setup (tracedraw-...-windows-x86_64-setup.exe) runs faster and can use all the memory. Install the 32-bit version anyway?
brazilianportuguese.Use64Setup=Este é o Fangcun Draw de 32 bits, para Windows de 32 bits. Seu Windows é de 64 bits: o instalador x86_64 (tracedraw-...-windows-x86_64-setup.exe) é mais rápido e pode usar toda a memória. Instalar a versão de 32 bits mesmo assim?
czech.Use64Setup=Toto je 32bitový Fangcun Draw pro 32bitová Windows. Vaše Windows jsou 64bitová: instalátor x86_64 (tracedraw-...-windows-x86_64-setup.exe) je rychlejší a může využít veškerou paměť. Přesto nainstalovat 32bitovou verzi?
dutch.Use64Setup=Dit is de 32-bits Fangcun Draw voor 32-bits Windows. Uw Windows is 64-bits: de x86_64-installatie (tracedraw-...-windows-x86_64-setup.exe) is sneller en kan al het geheugen gebruiken. Toch de 32-bits versie installeren?
french.Use64Setup=Ceci est Fangcun Draw 32 bits, pour Windows 32 bits. Votre Windows est en 64 bits : l'installateur x86_64 (tracedraw-...-windows-x86_64-setup.exe) est plus rapide et peut utiliser toute la mémoire. Installer quand même la version 32 bits ?
german.Use64Setup=Dies ist das 32-Bit-Fangcun Draw für 32-Bit-Windows. Ihr Windows ist 64-Bit: Das x86_64-Setup (tracedraw-...-windows-x86_64-setup.exe) ist schneller und kann den ganzen Arbeitsspeicher nutzen. Trotzdem die 32-Bit-Version installieren?
italian.Use64Setup=Questo è Fangcun Draw a 32 bit, per Windows a 32 bit. Il tuo Windows è a 64 bit: il setup x86_64 (tracedraw-...-windows-x86_64-setup.exe) è più veloce e può usare tutta la memoria. Installare comunque la versione a 32 bit?
japanese.Use64Setup=これは 32 ビット版 Windows 用の 32 ビット版 Fangcun Draw です。お使いの Windows は 64 ビット版です。x86_64 版のセットアップ (tracedraw-...-windows-x86_64-setup.exe) の方が速く、すべてのメモリを使えます。それでも 32 ビット版をインストールしますか?
polish.Use64Setup=To jest 32-bitowy Fangcun Draw dla 32-bitowego systemu Windows. Twój Windows jest 64-bitowy: instalator x86_64 (tracedraw-...-windows-x86_64-setup.exe) działa szybciej i może używać całej pamięci. Zainstalować mimo to wersję 32-bitową?
russian.Use64Setup=Это 32-битный Fangcun Draw для 32-битной Windows. Ваша Windows 64-битная: установщик x86_64 (tracedraw-...-windows-x86_64-setup.exe) работает быстрее и может использовать всю память. Всё равно установить 32-битную версию?
spanish.Use64Setup=Este es Fangcun Draw de 32 bits, para Windows de 32 bits. Su Windows es de 64 bits: el instalador x86_64 (tracedraw-...-windows-x86_64-setup.exe) es más rápido y puede usar toda la memoria. ¿Instalar la versión de 32 bits de todos modos?
turkish.Use64Setup=Bu, 32 bit Windows için 32 bit Fangcun Draw'dur. Windows'unuz 64 bit: x86_64 kurulumu (tracedraw-...-windows-x86_64-setup.exe) daha hızlıdır ve tüm belleği kullanabilir. Yine de 32 bit sürüm kurulsun mu?
english.ExplorerTags=Show drawing tags, authors and rating in Explorer (all users)
brazilianportuguese.ExplorerTags=Mostrar etiquetas, autores e classificação dos desenhos no Explorer (todos os usuários)
czech.ExplorerTags=Zobrazit štítky, autory a hodnocení kreseb v Průzkumníku (všichni uživatelé)
dutch.ExplorerTags=Labels, auteurs en waardering van tekeningen tonen in Verkenner (alle gebruikers)
french.ExplorerTags=Afficher les mots-clés, auteurs et notes des dessins dans l'Explorateur (tous les utilisateurs)
german.ExplorerTags=Markierungen, Autoren und Bewertung von Zeichnungen im Explorer anzeigen (alle Benutzer)
italian.ExplorerTags=Mostra tag, autori e valutazione dei disegni in Esplora file (tutti gli utenti)
japanese.ExplorerTags=エクスプローラーに図面のタグ、作成者、評価を表示する (すべてのユーザー)
polish.ExplorerTags=Pokazuj tagi, autorów i ocenę rysunków w Eksploratorze (wszyscy użytkownicy)
russian.ExplorerTags=Показывать теги, авторов и оценку рисунков в Проводнике (все пользователи)
spanish.ExplorerTags=Mostrar etiquetas, autores y clasificación de los dibujos en el Explorador (todos los usuarios)
turkish.ExplorerTags=Çizimlerin etiketlerini, yazarlarını ve derecelendirmesini Gezgin'de göster (tüm kullanıcılar)
english.AddToPath=Add tracedraw-cli to PATH
english.CommandLine=Command line:
brazilianportuguese.AddToPath=Adicionar tracedraw-cli ao PATH
brazilianportuguese.CommandLine=Linha de comando:
czech.AddToPath=Přidat tracedraw-cli do proměnné PATH
czech.CommandLine=Příkazový řádek:
dutch.AddToPath=tracedraw-cli aan PATH toevoegen
dutch.CommandLine=Opdrachtregel:
french.AddToPath=Ajouter tracedraw-cli au PATH
french.CommandLine=Ligne de commande :
german.AddToPath=tracedraw-cli zum PATH hinzufügen
german.CommandLine=Befehlszeile:
italian.AddToPath=Aggiungi tracedraw-cli al PATH
italian.CommandLine=Riga di comando:
japanese.AddToPath=tracedraw-cli を PATH に追加する
japanese.CommandLine=コマンドライン:
polish.AddToPath=Dodaj tracedraw-cli do zmiennej PATH
polish.CommandLine=Wiersz poleceń:
russian.AddToPath=Добавить tracedraw-cli в PATH
russian.CommandLine=Командная строка:
spanish.AddToPath=Añadir tracedraw-cli al PATH
spanish.CommandLine=Línea de comandos:
turkish.AddToPath=tracedraw-cli'yi PATH'e ekle
turkish.CommandLine=Komut satırı:
english.AppLanguageTitle=Fangcun Draw's language
english.AppLanguageDescription=Choose the language Fangcun Draw starts in. System language follows the language of Windows. You can change it later in Tools > Options > Global > General.
english.AppLanguageSystem=System language
brazilianportuguese.AppLanguageTitle=Idioma do Fangcun Draw
brazilianportuguese.AppLanguageDescription=Escolha o idioma em que o Fangcun Draw inicia. Idioma do sistema segue o idioma do Windows. Você pode mudá-lo depois em Ferramentas > Opções > Global > Geral.
brazilianportuguese.AppLanguageSystem=Idioma do sistema
czech.AppLanguageTitle=Jazyk aplikace Fangcun Draw
czech.AppLanguageDescription=Vyberte jazyk, ve kterém se Fangcun Draw spustí. Jazyk systému se řídí jazykem Windows. Později jej můžete změnit v Nástroje > Možnosti > Globální > Obecné.
czech.AppLanguageSystem=Jazyk systému
dutch.AppLanguageTitle=Taal van Fangcun Draw
dutch.AppLanguageDescription=Kies de taal waarin Fangcun Draw start. Systeemtaal volgt de taal van Windows. U kunt dit later wijzigen via Extra > Opties > Algemeen > Algemeen.
dutch.AppLanguageSystem=Systeemtaal
french.AppLanguageTitle=Langue de Fangcun Draw
french.AppLanguageDescription=Choisissez la langue dans laquelle Fangcun Draw démarre. Langue du système suit la langue de Windows. Vous pourrez la changer plus tard dans Outils > Options > Global > Général.
french.AppLanguageSystem=Langue du système
german.AppLanguageTitle=Sprache von Fangcun Draw
german.AppLanguageDescription=Wählen Sie die Sprache, in der Fangcun Draw startet. Systemsprache folgt der Sprache von Windows. Sie können sie später unter Extras > Optionen > Global > Allgemein ändern.
german.AppLanguageSystem=Systemsprache
italian.AppLanguageTitle=Lingua di Fangcun Draw
italian.AppLanguageDescription=Scegli la lingua in cui si avvia Fangcun Draw. Lingua del sistema segue la lingua di Windows. Potrai cambiarla in seguito in Strumenti > Opzioni > Globale > Generale.
italian.AppLanguageSystem=Lingua del sistema
japanese.AppLanguageTitle=Fangcun Draw の言語
japanese.AppLanguageDescription=Fangcun Draw を起動する言語を選んでください。「システムの言語」は Windows の言語に従います。あとから [ツール] > [オプション] > [グローバル] > [全般] で変更できます。
japanese.AppLanguageSystem=システムの言語
polish.AppLanguageTitle=Język programu Fangcun Draw
polish.AppLanguageDescription=Wybierz język, w którym uruchomi się Fangcun Draw. Język systemu podąża za językiem Windows. Możesz go później zmienić w Narzędzia > Opcje > Globalne > Ogólne.
polish.AppLanguageSystem=Język systemu
russian.AppLanguageTitle=Язык Fangcun Draw
russian.AppLanguageDescription=Выберите язык, на котором запускается Fangcun Draw. «Язык системы» следует языку Windows. Его можно изменить позже: Сервис > Параметры > Общие > Основные.
russian.AppLanguageSystem=Язык системы
spanish.AppLanguageTitle=Idioma de Fangcun Draw
spanish.AppLanguageDescription=Elija el idioma en que se inicia Fangcun Draw. Idioma del sistema sigue el idioma de Windows. Puede cambiarlo más tarde en Herramientas > Opciones > Global > General.
spanish.AppLanguageSystem=Idioma del sistema
turkish.AppLanguageTitle=Fangcun Draw dili
turkish.AppLanguageDescription=Fangcun Draw'ın hangi dilde başlayacağını seçin. Sistem dili, Windows'un dilini izler. Daha sonra Araçlar > Seçenekler > Genel > Genel bölümünden değiştirebilirsiniz.
turkish.AppLanguageSystem=Sistem dili

[Tasks]
Name: "desktopicon"; Description: "{cm:CreateDesktopIcon}"; GroupDescription: "{cm:AdditionalIcons}"
Name: "addtopath"; Description: "{cm:AddToPath}"; GroupDescription: "{cm:CommandLine}"
; Explorer shows the drawing's tags, authors and rating (#5344): off
; unless ticked; Explorer reads property handlers from the machine's keys
; alone, so only an install for all users offers it.
Name: "explorertags"; Description: "{cm:ExplorerTags}"; Flags: unchecked; Check: IsAdminInstallMode

[Files]
Source: "{#SrcDir}\tracedraw.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#SrcDir}\tracedraw-cli.exe"; DestDir: "{app}"; Flags: ignoreversion
; Explorer thumbnails of .tdraw drawings (the first page)
Source: "{#SrcDir}\tracedraw_thumbnailer.dll"; DestDir: "{app}"; Flags: ignoreversion restartreplace uninsrestartdelete
Source: "..\..\README.md"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\..\LICENSE-MIT"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\..\LICENSE-APACHE"; DestDir: "{app}"; Flags: ignoreversion

[Icons]
Name: "{group}\方寸 Draw"; Filename: "{app}\tracedraw.exe"
Name: "{group}\{cm:UninstallProgram,方寸 Draw}"; Filename: "{uninstallexe}"
Name: "{autodesktop}\方寸 Draw"; Filename: "{app}\tracedraw.exe"; Tasks: desktopicon

[Registry]
; .tdraw file association
Root: HKA; Subkey: "Software\Classes\.tdraw"; ValueType: string; ValueName: ""; ValueData: "TraceDraw.Document"; Flags: uninsdeletevalue
Root: HKA; Subkey: "Software\Classes\TraceDraw.Document"; ValueType: string; ValueName: ""; ValueData: "Fangcun Draw Document"; Flags: uninsdeletekey
Root: HKA; Subkey: "Software\Classes\TraceDraw.Document\DefaultIcon"; ValueType: string; ValueName: ""; ValueData: "{app}\tracedraw.exe,0"
Root: HKA; Subkey: "Software\Classes\TraceDraw.Document\shell\open\command"; ValueType: string; ValueName: ""; ValueData: """{app}\tracedraw.exe"" ""%1"""
; Explorer shows a .tdraw file as a picture of its first page: the
; thumbnail provider in tracedraw_thumbnailer.dll (apps/tracedraw-thumbnailer)
Root: HKA; Subkey: "Software\Classes\CLSID\{{6B1E5D3A-2F41-4C8E-9B7A-1D2C3E4F5A60}"; ValueType: string; ValueName: ""; ValueData: "Fangcun Draw thumbnails"; Flags: uninsdeletekey
Root: HKA; Subkey: "Software\Classes\CLSID\{{6B1E5D3A-2F41-4C8E-9B7A-1D2C3E4F5A60}\InprocServer32"; ValueType: string; ValueName: ""; ValueData: "{app}\tracedraw_thumbnailer.dll"
Root: HKA; Subkey: "Software\Classes\CLSID\{{6B1E5D3A-2F41-4C8E-9B7A-1D2C3E4F5A60}\InprocServer32"; ValueType: string; ValueName: "ThreadingModel"; ValueData: "Apartment"
Root: HKA; Subkey: "Software\Classes\CLSID\{{6B1E5D3A-2F41-4C8E-9B7A-1D2C3E4F5A60}"; ValueType: dword; ValueName: "DisableProcessIsolation"; ValueData: "0"
Root: HKA; Subkey: "Software\Classes\.tdraw\ShellEx\{{e357fccd-a995-4576-b01f-234630154e96}"; ValueType: string; ValueName: ""; ValueData: "{{6B1E5D3A-2F41-4C8E-9B7A-1D2C3E4F5A60}"; Flags: uninsdeletekey
Root: HKA; Subkey: "Software\Classes\TraceDraw.Document\ShellEx\{{e357fccd-a995-4576-b01f-234630154e96}"; ValueType: string; ValueName: ""; ValueData: "{{6B1E5D3A-2F41-4C8E-9B7A-1D2C3E4F5A60}"; Flags: uninsdeletekey
; Kept when another program takes .tdraw's default (Open With, a
; UserChoice): Explorer reads this key whichever program opens the file.
Root: HKA; Subkey: "Software\Classes\SystemFileAssociations\.tdraw\ShellEx\{{e357fccd-a995-4576-b01f-234630154e96}"; ValueType: string; ValueName: ""; ValueData: "{{6B1E5D3A-2F41-4C8E-9B7A-1D2C3E4F5A60}"; Flags: uninsdeletekey
; Thumbnails of .cdr files too (#3239), in the fallback key alone:
; Explorer asks the program that owns .cdr first, so one that draws its
; own thumbnails keeps doing so.
Root: HKA; Subkey: "Software\Classes\SystemFileAssociations\.cdr\ShellEx\{{e357fccd-a995-4576-b01f-234630154e96}"; ValueType: string; ValueName: ""; ValueData: "{{6B1E5D3A-2F41-4C8E-9B7A-1D2C3E4F5A60}"; Flags: uninsdeletekey
; The Preview Pane shows every page of a .tdraw drawing (#4455): the
; preview handler in the same DLL, run by Windows in its preview host
; (the AppID: prevhost.exe, the 32-bit one for the x86 build on 64-bit
; Windows).
Root: HKA; Subkey: "Software\Classes\CLSID\{{3C9B0727-3F4F-4DFB-9993-68CAF8283667}"; ValueType: string; ValueName: ""; ValueData: "Fangcun Draw preview"; Flags: uninsdeletekey
Root: HKA; Subkey: "Software\Classes\CLSID\{{3C9B0727-3F4F-4DFB-9993-68CAF8283667}\InprocServer32"; ValueType: string; ValueName: ""; ValueData: "{app}\tracedraw_thumbnailer.dll"
Root: HKA; Subkey: "Software\Classes\CLSID\{{3C9B0727-3F4F-4DFB-9993-68CAF8283667}\InprocServer32"; ValueType: string; ValueName: "ThreadingModel"; ValueData: "Apartment"
#if Arch == "x86"
Root: HKA; Subkey: "Software\Classes\CLSID\{{3C9B0727-3F4F-4DFB-9993-68CAF8283667}"; ValueType: string; ValueName: "AppID"; ValueData: "{{534A1E02-D58F-44f0-B58B-36CBED287C7C}"; Check: IsWin64
Root: HKA; Subkey: "Software\Classes\CLSID\{{3C9B0727-3F4F-4DFB-9993-68CAF8283667}"; ValueType: string; ValueName: "AppID"; ValueData: "{{6d2b5079-2f0b-48dd-ab7f-97cec514d30b}"; Check: not IsWin64
#else
Root: HKA; Subkey: "Software\Classes\CLSID\{{3C9B0727-3F4F-4DFB-9993-68CAF8283667}"; ValueType: string; ValueName: "AppID"; ValueData: "{{6d2b5079-2f0b-48dd-ab7f-97cec514d30b}"
#endif
Root: HKA; Subkey: "Software\Microsoft\Windows\CurrentVersion\PreviewHandlers"; ValueType: string; ValueName: "{{3C9B0727-3F4F-4DFB-9993-68CAF8283667}"; ValueData: "Fangcun Draw preview"; Flags: uninsdeletevalue
Root: HKA; Subkey: "Software\Classes\.tdraw\ShellEx\{{8895b1c6-b41f-4c1c-a562-0d564250836f}"; ValueType: string; ValueName: ""; ValueData: "{{3C9B0727-3F4F-4DFB-9993-68CAF8283667}"; Flags: uninsdeletekey
Root: HKA; Subkey: "Software\Classes\TraceDraw.Document\ShellEx\{{8895b1c6-b41f-4c1c-a562-0d564250836f}"; ValueType: string; ValueName: ""; ValueData: "{{3C9B0727-3F4F-4DFB-9993-68CAF8283667}"; Flags: uninsdeletekey
Root: HKA; Subkey: "Software\Classes\SystemFileAssociations\.tdraw\ShellEx\{{8895b1c6-b41f-4c1c-a562-0d564250836f}"; ValueType: string; ValueName: ""; ValueData: "{{3C9B0727-3F4F-4DFB-9993-68CAF8283667}"; Flags: uninsdeletekey
; .cdr files in the fallback key alone, as for their thumbnails.
Root: HKA; Subkey: "Software\Classes\SystemFileAssociations\.cdr\ShellEx\{{8895b1c6-b41f-4c1c-a562-0d564250836f}"; ValueType: string; ValueName: ""; ValueData: "{{3C9B0727-3F4F-4DFB-9993-68CAF8283667}"; Flags: uninsdeletekey
; Explorer's Tags, Authors, Subject, Comments, Copyright and Rating of a
; .tdraw drawing, from File > Document Properties (#5344): the property
; handler in tracedraw_thumbnailer.dll, when the setup task is ticked.
Root: HKA; Subkey: "Software\Classes\CLSID\{{5AD640E7-E716-4FF3-9671-85DC6BF28EA6}"; ValueType: string; ValueName: ""; ValueData: "Fangcun Draw properties"; Flags: uninsdeletekey; Tasks: explorertags
Root: HKA; Subkey: "Software\Classes\CLSID\{{5AD640E7-E716-4FF3-9671-85DC6BF28EA6}\InprocServer32"; ValueType: string; ValueName: ""; ValueData: "{app}\tracedraw_thumbnailer.dll"; Tasks: explorertags
Root: HKA; Subkey: "Software\Classes\CLSID\{{5AD640E7-E716-4FF3-9671-85DC6BF28EA6}\InprocServer32"; ValueType: string; ValueName: "ThreadingModel"; ValueData: "Apartment"; Tasks: explorertags
Root: HKLM; Subkey: "Software\Microsoft\Windows\CurrentVersion\PropertySystem\PropertyHandlers\.tdraw"; ValueType: string; ValueName: ""; ValueData: "{{5AD640E7-E716-4FF3-9671-85DC6BF28EA6}"; Flags: uninsdeletekey; Tasks: explorertags
Root: HKA; Subkey: "Software\Classes\SystemFileAssociations\.tdraw"; ValueType: string; ValueName: "PreviewDetails"; ValueData: "prop:System.Keywords;System.Author;System.Subject;System.Rating;System.Comment;System.Copyright;System.DateModified;System.Size"; Flags: uninsdeletevalue; Tasks: explorertags
Root: HKA; Subkey: "Software\Classes\SystemFileAssociations\.tdraw"; ValueType: string; ValueName: "FullDetails"; ValueData: "prop:System.PropGroup.Description;System.Subject;System.Rating;System.Keywords;System.Comment;System.PropGroup.Origin;System.Author;System.Copyright;System.PropGroup.FileSystem;System.ItemNameDisplay;System.ItemType;System.ItemFolderPathDisplay;System.Size;System.DateCreated;System.DateModified"; Flags: uninsdeletevalue; Tasks: explorertags
Root: HKA; Subkey: "Software\Classes\SystemFileAssociations\.tdraw"; ValueType: string; ValueName: "InfoTip"; ValueData: "prop:System.ItemType;System.Keywords;System.Author;System.Rating;System.Size;System.DateModified"; Flags: uninsdeletevalue; Tasks: explorertags
; "Open with TraceDraw" for .cdr, without stealing the default
Root: HKA; Subkey: "Software\Classes\.cdr\OpenWithProgids"; ValueType: string; ValueName: "TraceDraw.Document"; ValueData: ""; Flags: uninsdeletevalue
; "Open with TraceDraw" for pictures, without stealing their default: a
; picture opened so becomes a new drawing holding it (#2600)
Root: HKA; Subkey: "Software\Classes\TraceDraw.Picture"; ValueType: string; ValueName: ""; ValueData: "Picture"; Flags: uninsdeletekey
Root: HKA; Subkey: "Software\Classes\TraceDraw.Picture\DefaultIcon"; ValueType: string; ValueName: ""; ValueData: "{app}\tracedraw.exe,0"
Root: HKA; Subkey: "Software\Classes\TraceDraw.Picture\shell\open\command"; ValueType: string; ValueName: ""; ValueData: """{app}\tracedraw.exe"" ""%1"""
Root: HKA; Subkey: "Software\Classes\.png\OpenWithProgids"; ValueType: string; ValueName: "TraceDraw.Picture"; ValueData: ""; Flags: uninsdeletevalue
Root: HKA; Subkey: "Software\Classes\.jpg\OpenWithProgids"; ValueType: string; ValueName: "TraceDraw.Picture"; ValueData: ""; Flags: uninsdeletevalue
Root: HKA; Subkey: "Software\Classes\.jpeg\OpenWithProgids"; ValueType: string; ValueName: "TraceDraw.Picture"; ValueData: ""; Flags: uninsdeletevalue
Root: HKA; Subkey: "Software\Classes\.bmp\OpenWithProgids"; ValueType: string; ValueName: "TraceDraw.Picture"; ValueData: ""; Flags: uninsdeletevalue
Root: HKA; Subkey: "Software\Classes\.gif\OpenWithProgids"; ValueType: string; ValueName: "TraceDraw.Picture"; ValueData: ""; Flags: uninsdeletevalue
Root: HKA; Subkey: "Software\Classes\.webp\OpenWithProgids"; ValueType: string; ValueName: "TraceDraw.Picture"; ValueData: ""; Flags: uninsdeletevalue
Root: HKA; Subkey: "Software\Classes\.tif\OpenWithProgids"; ValueType: string; ValueName: "TraceDraw.Picture"; ValueData: ""; Flags: uninsdeletevalue
Root: HKA; Subkey: "Software\Classes\.tiff\OpenWithProgids"; ValueType: string; ValueName: "TraceDraw.Picture"; ValueData: ""; Flags: uninsdeletevalue
; TraceDraw's language as chosen on the "TraceDraw's language" page:
; "system" (System language) or one of the app's codes (en, pt-BR,
; zh-TW...). The app reads it at start while no language was picked in
; its Options (docs/behavior/language.md); HKA is HKCU for an install for
; the user alone, HKLM for one for all users.
Root: HKA; Subkey: "Software\TraceDraw"; ValueType: string; ValueName: "InstallerLanguage"; ValueData: "{code:ChosenAppLanguage}"; Flags: uninsdeletevalue uninsdeletekeyifempty
; PATH
Root: HKA; Subkey: "{code:PathRegKey}"; ValueType: expandsz; ValueName: "Path"; ValueData: "{olddata};{app}"; Tasks: addtopath; Check: NeedsAddPath('{app}')

[Run]
Filename: "{app}\tracedraw.exe"; Description: "{cm:LaunchProgram,方寸 Draw}"; Flags: nowait postinstall skipifsilent shellexec runasoriginaluser
; Help > Updates > Install runs this setup quietly with /relaunch=1 once TraceDraw has
; exited; the new version then starts by itself (the entry above is for the wizard).
Filename: "{app}\tracedraw.exe"; Flags: nowait shellexec runasoriginaluser; Check: RelaunchRequested

[Code]
var
  LanguagePage: TWizardPage;
  LanguageCombo: TNewComboBox;
  LanguageCodes: TStringList;

// TraceDraw's language for a Windows language id (GetUILanguage): the
// same table as language_for_langid in apps/tracedraw/src/i18n.rs (a
// test there reads this one). '' for a language TraceDraw does not have.
function AppLanguageForLangId(Id: Integer): String;
begin
  case Id of
    $0404: Result := 'zh-TW';
    $0C04: Result := 'zh-TW';
    $1404: Result := 'zh-TW';
    $7C04: Result := 'zh-TW';
  else
    case Id and $3FF of
      $09: Result := 'en';
      $04: Result := 'zh-CN';
      $39: Result := 'hi';
      $0A: Result := 'es';
      $0C: Result := 'fr';
      $01: Result := 'ar';
      $45: Result := 'bn';
      $19: Result := 'ru';
      $16: Result := 'pt-BR';
      $21: Result := 'id';
      $07: Result := 'de';
      $11: Result := 'ja';
      $10: Result := 'it';
      $13: Result := 'nl';
      $15: Result := 'pl';
      $1F: Result := 'tr';
      $05: Result := 'cs';
      $54: Result := 'lo';
      $2A: Result := 'vi';
      $22: Result := 'uk';
      $12: Result := 'ko';
      $0E: Result := 'hu';
    else
      Result := '';
    end;
  end;
end;

procedure AddAppLanguage(Code, Name: String);
begin
  LanguageCodes.Add(Code);
  LanguageCombo.Items.Add(Name);
end;

// The "TraceDraw's language" page: System language (with the language it
// gives here) first and selected, then every interface language. A
// reinstall selects what the last install recorded; /APPLANGUAGE=<code>
// or /APPLANGUAGE=system on the command line selects that (for silent
// installs).
procedure InitializeWizard;
var
  SystemCode, Wanted: String;
  Index: Integer;
begin
  LanguagePage := CreateCustomPage(wpSelectTasks,
    CustomMessage('AppLanguageTitle'), CustomMessage('AppLanguageDescription'));
  LanguageCombo := TNewComboBox.Create(LanguagePage);
  LanguageCombo.Parent := LanguagePage.Surface;
  LanguageCombo.Style := csDropDownList;
  LanguageCombo.Width := LanguagePage.SurfaceWidth;
  LanguageCodes := TStringList.Create;
  LanguageCodes.Add('system');
  LanguageCombo.Items.Add(CustomMessage('AppLanguageSystem'));
  // The same languages and order as LANGUAGES in i18n.rs.
  AddAppLanguage('en', 'English');
  AddAppLanguage('zh-CN', '中文（简体）');
  AddAppLanguage('hi', 'हिन्दी');
  AddAppLanguage('es', 'Español');
  AddAppLanguage('fr', 'Français');
  AddAppLanguage('ar', 'العربية');
  AddAppLanguage('bn', 'বাংলা');
  AddAppLanguage('ru', 'Русский');
  AddAppLanguage('pt-BR', 'Português (Brasil)');
  AddAppLanguage('id', 'Bahasa Indonesia');
  AddAppLanguage('de', 'Deutsch');
  AddAppLanguage('ja', '日本語');
  AddAppLanguage('zh-TW', '中文（繁體）');
  AddAppLanguage('it', 'Italiano');
  AddAppLanguage('nl', 'Nederlands');
  AddAppLanguage('pl', 'Polski');
  AddAppLanguage('tr', 'Türkçe');
  AddAppLanguage('cs', 'Čeština');
  AddAppLanguage('lo', 'ພາສາລາວ');
  AddAppLanguage('vi', 'Tiếng Việt');
  AddAppLanguage('eo', 'Esperanto');
  AddAppLanguage('uk', 'Українська');
  AddAppLanguage('ko', '한국어');
  AddAppLanguage('hu', 'Magyar');
  SystemCode := AppLanguageForLangId(GetUILanguage);
  if SystemCode = '' then
    SystemCode := 'en';
  Index := LanguageCodes.IndexOf(SystemCode);
  if Index > 0 then
    LanguageCombo.Items[0] := CustomMessage('AppLanguageSystem') + ' (' + LanguageCombo.Items[Index] + ')';
  Wanted := ExpandConstant('{param:APPLANGUAGE|}');
  if Wanted = '' then
    if not RegQueryStringValue(HKA, 'Software\TraceDraw', 'InstallerLanguage', Wanted) then
      Wanted := '';
  Index := LanguageCodes.IndexOf(Trim(Wanted));
  if Index < 0 then
    Index := 0;
  LanguageCombo.ItemIndex := Index;
end;

// What the [Registry] entry records: 'system' or a language code.
function ChosenAppLanguage(Param: String): String;
begin
  Result := 'system';
  if (LanguageCombo <> nil) and (LanguageCombo.ItemIndex >= 0) and
     (LanguageCombo.ItemIndex < LanguageCodes.Count) then
    Result := LanguageCodes[LanguageCombo.ItemIndex];
end;

// The thumbnail handler of the copy installed before is loaded by Explorer
// whenever it shows .cdr or .tdraw pictures, and a file in use stopped a
// quiet update with no word (Help > Updates runs this setup with
// /SUPPRESSMSGBOXES, which answers Abort; restartreplace needs
// administrative rights, which an install for the current user has not,
// #3816). A loaded file can still be renamed, so it is moved aside before
// the files go in; the copies moved aside are deleted at the end when
// nothing holds them any more, else by TraceDraw at its next start.
procedure MoveAsideInUse(Name: String);
var
  Path, Aside: String;
  N: Integer;
begin
  Path := ExpandConstant('{app}\') + Name;
  if not FileExists(Path) then
    exit;
  if DeleteFile(Path) then
    exit;
  N := 0;
  repeat
    N := N + 1;
    Aside := Path + '.' + IntToStr(N) + '.old';
  until (not FileExists(Aside)) or (N > 99);
  if RenameFile(Path, Aside) then
    Log('Moved ' + Path + ' aside to ' + Aside)
  else
    Log('Could not move ' + Path + ' aside');
end;

procedure DeleteMovedAside(Name: String);
var
  FindRec: TFindRec;
begin
  if FindFirst(ExpandConstant('{app}\') + Name + '.*.old', FindRec) then
  begin
    try
      repeat
        DeleteFile(ExpandConstant('{app}\') + FindRec.Name);
      until not FindNext(FindRec);
    finally
      FindClose(FindRec);
    end;
  end;
end;

#if Arch == "x86_64"
// A 32-bit copy installed for all users sits in Program Files (x86) and
// is listed in the 32-bit registry, where this setup does not look: it
// would stay beside the new one. This happens when a 32-bit copy on
// 64-bit Windows updates to this build (#4524). Its uninstaller is run
// quietly first (it copies itself and returns at once, so the setup
// waits up to a minute for its entry to go); the settings stay, they
// are not in its folder. A copy installed for one user shares the
// registry entry and folder with this setup and is simply replaced.
procedure RemoveOld32BitCopy;
var
  Key, Uninstaller: String;
  Code, Waited: Integer;
begin
  if not IsAdminInstallMode then
    exit;
  Key := 'Software\Microsoft\Windows\CurrentVersion\Uninstall\{7E6E3B5C-4C1E-4F7B-9D7A-2B9D5C1A0E11}_is1';
  if not RegQueryStringValue(HKLM32, Key, 'UninstallString', Uninstaller) then
    exit;
  Uninstaller := RemoveQuotes(Uninstaller);
  if not FileExists(Uninstaller) then
    exit;
  if not Exec(Uninstaller, '/VERYSILENT /SUPPRESSMSGBOXES /NORESTART', '', SW_HIDE, ewWaitUntilTerminated, Code) then
    exit;
  Waited := 0;
  while RegKeyExists(HKLM32, Key) and (Waited < 60) do
  begin
    Sleep(1000);
    Waited := Waited + 1;
  end;
end;
#endif

procedure CurStepChanged(CurStep: TSetupStep);
begin
  if CurStep = ssInstall then
  begin
#if Arch == "x86_64"
    RemoveOld32BitCopy;
#endif
    MoveAsideInUse('tracedraw_thumbnailer.dll');
  end
  else if CurStep = ssPostInstall then
    DeleteMovedAside('tracedraw_thumbnailer.dll');
end;

// Help > Updates > Install runs this setup with /relaunch=1: the new
// version then starts by itself (the [Run] entry that checks this).
function RelaunchRequested: Boolean;
begin
  Result := ExpandConstant('{param:relaunch|0}') = '1';
end;

function PathRegKey(Param: string): string;
begin
  if IsAdminInstallMode then
    Result := 'SYSTEM\CurrentControlSet\Control\Session Manager\Environment'
  else
    Result := 'Environment';
end;

function NeedsAddPath(Param: string): boolean;
var
  OrigPath: string;
  Root: Integer;
begin
  if IsAdminInstallMode then Root := HKLM else Root := HKCU;
  if not RegQueryStringValue(Root, PathRegKey(''), 'Path', OrigPath) then
  begin
    Result := True;
    exit;
  end;
  Result := Pos(';' + Uppercase(ExpandConstant(Param)) + ';', ';' + Uppercase(OrigPath) + ';') = 0;
end;

#if Arch == "x86"
// The 32-bit setup on 64-bit Windows: recommend the x86_64 setup, go on
// when the user says so.
function InitializeSetup(): Boolean;
begin
  Result := True;
  if IsWin64 then
    Result := MsgBox(CustomMessage('Use64Setup'), mbConfirmation, MB_YESNO) = IDYES;
end;
#endif
