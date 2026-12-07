# Manual music preview test links

Open a Viewer build that includes [PR #5947](https://github.com/Aurora-Viewer/Aurora-Viewer/pull/5947). Copy the block using GitHub's copy button, then paste and send one URL at a time in a test conversation. This gives each link its own chat card. The order is Spotify, Apple Music, YouTube Music, Suno and SoundCloud.

```text
https://open.spotify.com/track/0F1G4ssr0RMdm9h0GEbt40
https://open.spotify.com/album/3mlVZ7OTZgKJJAr275tHZX
https://open.spotify.com/playlist/37i9dQZF1FbFyZZpzoqPTf

https://music.apple.com/us/album/dreams/594061854?i=594061856
https://music.apple.com/us/album/1989/1440935467
https://music.apple.com/us/playlist/todays-hits/pl.f4d106fed2bd41149aaacabb233eb5eb

https://music.youtube.com/watch?v=K4DyBUG242c
https://music.youtube.com/playlist?list=PLRBp0Fe2Gpgmdybd_lCTM_lqLihVncsHT

https://suno.com/song/015e1b03-5f5e-428c-9a5b-4da71ae8338f
https://suno.com/album/deccc9cc-c00c-4f4b-aa55-de290f47bfb6
https://suno.com/playlist/c0296254-515c-4cde-8d79-d679850277f9

https://soundcloud.com/erasedtapes/olafur-arnalds-poland
https://soundcloud.com/monstercat/sets/monstercat-uncaged-vol-1
https://soundcloud.com/good_playlists/sets/chill-music
```

Under **Known sites**, **Show details** should populate one card. **Always show details…** should populate the other supported cards from that provider after confirmation with the players still closed. YouTube Music uses the existing YouTube rule. For playback, open one card at a time. Suno collections may offer **Listen on Suno** alongside the track list. A provider's region, account, or embed restrictions may affect playback.

[Optional launcher source and automated cases](README.md).
