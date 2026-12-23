# Essai de l'application Mac sur une machine de GitHub. Provisoire, jamais dans main.
set -x
sw_vers; sysctl -n machdep.cpu.brand_string; system_profiler SPDisplaysDataType | head -30
codesign -dv --verbose=2 /Applications/lec360.app
spctl --assess -vv /Applications/lec360.app
defaults write -g AppleLanguages -array fr-FR en-US
bin=/Applications/lec360.app/Contents/MacOS
du -sh /Applications/lec360.app; ls /Applications/lec360.app/Contents/Frameworks
$bin/ffmpeg -hide_banner -encoders | grep -iE "videotoolbox|libx26"
clip=$HOME/Movies/essai.360
time $bin/ffmpeg -v error -f lavfi -i testsrc2=s=4096x1344:r=30000/1001:d=8 -f lavfi -i smptehdbars=s=4096x1344:r=30000/1001:d=8 -f lavfi -i sine=d=8 \
  -map 0:v -map 1:v -map 2:a -c:v libx265 -preset ultrafast -x265-params log-level=error -tag:v hvc1 -pix_fmt yuvj420p -c:a aac -f mp4 "$clip"
ls -la "$clip"
vue() { sleep "$2"; screencapture -x "vues/$1.png"; pgrep -fl MacOS/lec360; }
noms() {
  osascript <<'A'
tell application "System Events" to tell process "lec360"
  set out to ""
  repeat with e in (entire contents of window 1)
    try
      set out to out & (role of e) & " | " & (name of e as text) & " | " & (description of e as text) & " | " & (value of e as text) & linefeed
    end try
  end repeat
  return out
end tell
A
}
appuie() {
  osascript - "$1" <<'A'
on run argv
  tell application "System Events" to tell process "lec360"
    set frontmost to true
    repeat with e in (entire contents of window 1)
      try
        if (description of e as text) starts with item 1 of argv or (name of e as text) starts with item 1 of argv then
          click e
          return "appuyé : " & (description of e as text)
        end if
      end try
    end repeat
    return "introuvable"
  end tell
end run
A
}
open /Applications/lec360.app; vue 1-accueil 12
noms
open "$clip"; vue 2-clip 12
top -l 2 -n 8 -o cpu -stats pid,command,cpu,mem | tail -9
noms
appuie "Exporter"; vue 3-export 3
noms | head -80
appuie "Lancer"; vue 4-en-cours 4
osascript -e 'tell application "lec360" to quit'; vue 5-quitter-pendant 3
noms | head -80
appuie "Continuer"; vue 6-apres 60
ls -la "$HOME/Movies"; $bin/ffprobe -v error -show_entries stream=codec_name,codec_tag_string,width,height,nb_frames "$HOME"/Movies/*lec360*.mp4
osascript -e 'tell application "lec360" to quit'; sleep 4
pgrep -fl MacOS/lec360 && echo "TOUJOURS OUVERTE"
find "$HOME/Library/Application Support/lec360" "$HOME/Library/Caches/lec360" -type f -exec ls -la {} +
open "$clip"; vue 7-directement 12
pmset -g assertions | grep -i lec360
ls "$HOME/Library/Logs/DiagnosticReports"
for f in "$HOME"/Library/Logs/DiagnosticReports/lec360*; do head -c 6000 "$f"; done
osascript -e 'tell application "lec360" to quit'; sleep 2
# L'icône dans le Finder.
open /Applications; sleep 3
osascript -e 'tell application "Finder" to set current view of front window to icon view'
osascript -e 'tell application "Finder" to select file "lec360.app" of folder "Applications" of startup disk'
vue 8-finder 3
# Comme après un téléchargement avec Safari.
cp -R /Applications/lec360.app "$HOME/Desktop/"
xattr -r -w com.apple.quarantine "0081;$(printf %x "$(date +%s)");Safari;" "$HOME/Desktop/lec360.app"
spctl --assess -vv "$HOME/Desktop/lec360.app"
rm -rf /Applications/lec360.app
open "$HOME/Desktop/lec360.app"; vue 9-quarantaine 8
osascript -e 'tell application "System Events" to key code 53'; sleep 1
open "x-apple.systempreferences:com.apple.settings.PrivacySecurity.extension"; vue 10-reglages 6
osascript -e 'tell application "System Events" to tell process "System Settings" to key code 119'; vue 11-reglages-bas 3
