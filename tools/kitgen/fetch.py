"""Download the CC0 source recordings used by kitgen into ./cache.

Sources (both CC0-1.0, public domain):
  * Virtuosity Drums, Versilian Studios  https://github.com/sfzinstruments/virtuosity_drums
  * VCSL, Versilian Community Sample Library  https://github.com/sgossner/VCSL
"""

import pathlib
import sys
import urllib.parse
import urllib.request
from concurrent.futures import ThreadPoolExecutor

HERE = pathlib.Path(__file__).parent
CACHE = HERE / "cache"

VIRT = "https://raw.githubusercontent.com/sfzinstruments/virtuosity_drums/master/Samples/"
VCSL = "https://raw.githubusercontent.com/sgossner/VCSL/master/"
MICS = ["kickmic", "snaremic", "oh", "room"]

# (drum folder, file name without the mic prefix)
VIRT_HITS = [
    ("kick", "kick_snon_vl4_rr1"),
    ("kick", "kick_snon_vl3_rr2"),
    ("kick", "kick_snoff_vl4_rr2"),
    ("snare", "snare_center_vl36"),
    ("snare", "snare_center_vl28"),
    ("snare", "snare_rimshot_vl12"),
    ("snare", "snare_crossstick_vl16"),
    ("snare", "snare_flam_vl12"),
    ("snare", "snare_buzz_vl10"),
    ("snareoff", "snareoff_center_vl12"),
    ("hh", "hh_closed_vl4_rr1"),
    ("hh", "hh_closed_vl3_rr2"),
    ("hh", "hh_half_vl4_rr1"),
    ("hh", "hh_open_vl3_rr1"),
    ("hh", "hh_pedal_vl3_rr1"),
    ("ltom", "ltom_center_vl16"),
    ("htom", "htom_center_vl16"),
    ("crash", "crash_crash_vl3_rr1"),
    ("ride", "ride_ride_vl3_rr1"),
    ("ride", "ride_bell_vl3_rr1"),
    # more hits for the lo-fi kits
    ("kick", "kick_snon_vl4_rr3"),
    ("kick", "kick_snon_vl2_rr1"),
    ("kick", "kick_snoff_vl4_rr1"),
    ("kick", "kick_snoff_vl3_rr3"),
    ("snare", "snare_offcenter_vl36"),
    ("snare", "snare_offcenter_vl24"),
    ("snare", "snare_muted_vl16"),
    ("snare", "snare_halfopen_vl16"),
    ("snare", "snare_stickshot1_vl8"),
    ("snare", "snare_center_vl32"),
    ("snare", "snare_crossstick_vl12"),
    ("snareoff", "snareoff_muted_vl12"),
    ("snareoff", "snareoff_offcenter_vl12"),
    ("hh", "hh_closed_vl4_rr3"),
    ("hh", "hh_closed_vl2_rr1"),
    ("hh", "hh_half_vl3_rr2"),
    ("hh", "hh_open_vl2_rr2"),
    ("hh", "hh_pedal_vl2_rr2"),
    ("ride", "ride_ride_vl2_rr2"),
    ("flatride", "flatride_ride_vl3_rr1"),
]

M = "Membranophones/Struck Membranophones/"
I = "Idiophones/Struck Idiophones/"
VCSL_FILES = (
    [M + f"Darbuka/Darbuka_{n}_hit_vl{v}_rr{r}.wav" for n in range(1, 6) for v in (1, 2) for r in (1, 2)]
    + [M + "Frame Drum/" + n + ".wav" for n in (
        "HDrumL_Hit_v3_rr1_Sum", "HDrumL_HitMuted_v3_rr1_Sum", "HDrumL_Hand_rr1_Sum",
        "HDrumS_Hit_v3_rr1_Sum", "HDrumS_HitMuted_v3_rr1_Sum", "HDrumS_Hand_v1_rr1_Sum")]
    + [M + "Conga/" + n + "_Sum.wav" for n in (
        "Conga_HitN_v3_rr1", "Conga_HitFM_v2_rr1", "Quinto_HitN_v3_rr1",
        "Quinto_HitFM1_v2_rr1", "Tumba_HitN_v2_rr1", "Tumba_HitFM_v4_rr1")]
    + [M + "Bongos/" + n + "_Mid.wav" for n in (
        "BongoH_Hit1_v3_rr1", "BongoH_HitMuted1_v3_rr1", "BongoL_Hit1_v3_rr1", "BongoL_HitMuted2_v3_rr1")]
    + [M + "Bass Drum 1/BDrumNew_hit_v7_rr1_Sum.wav"]
    + [I + "Cowbells/" + n + "_rr1_Mid.wav" for n in (
        "Cowbell1_Hit_v4", "Cowbell1_Muted_v3", "Cowbell2_Normal_v3", "Cowbell2_Muted_v3")]
    + [I + "Claves/Claves1_Hit_v3_rr1_Mid.wav", I + "Claves/Claves2_Hit_v3_rr1_Mid.wav"]
    + [I + "Shaker, Small/" + n + ".wav" for n in (
        "Mid_ShakerDouble_Down_rr1", "Mid_ShakerDouble_Up_rr1", "Mid_ShakerHighFaster_Down_rr1", "Mid_Shaker_Slap_rr1")]
    + [I + "Shaker, Large/LShaker_Hit_rr1_Mid.wav", I + "Shaker, Large/LShaker_Shake1D_rr2_Mid.wav"]
    + [I + "Tambourine 1/Tamb1_Hit_v2_rr1_Mid.wav", I + "Tambourine 1/Tamb1_Shake_rr1_Mid.wav",
       I + "Tambourine 2/Tamb2_Hit_v2_rr2_Mid.wav", I + "Tambourine 2/Tamb2_Shake_rr3_Mid.wav"]
    + [I + "Finger Cymbals/Fing_Cymb.wav"]
    + [I + "Cabasa/Cabasa1_Hit_rr1_Mid.wav", I + "Cabasa/Cabasa1_Rub_v2_rr1_Mid.wav"]
    + [I + "Guiro/Guiro_Fast_rr1_Mid.wav", I + "Guiro/Guiro_Hit_rr1_Mid.wav"]
    + [I + "Agogo Bells/Agogo_High_v3_rr1_Mid.wav", I + "Agogo Bells/Agogo_Low_v2_rr1_Mid.wav"]
    + [I + f"Claps/Clap_rr{n}.wav" for n in (1, 2, 3, 4)]
    + [I + "Claps/SoloClap_vl3.wav", I + "Claps/SoloClap_vl4.wav"]
    + [I + "Cajon/Cajon_hit1_fff_rr1.wav", I + "Cajon/Cajon_hit2_f_rr1.wav", I + "Cajon/Cajon_hit3_f_rr1.wav"]
    + [I + "Woodblock/wood_click_ff.wav", I + "Woodblock/wood_click3_vl2.wav"]
    + [I + "Triangles/Triangle1_HitFM_v1_rr1_Mid.wav", I + "Triangles/Triangle1_HitM_v1_rr2_Mid.wav"]
    + [I + "Vibraslap/Legacy/vibraslap_rr1.wav", I + "Sleigh Bells/Sleighbells_Hit_rr1_Mid.wav",
       I + "Mark Trees/Legacy/windchimes_fastAsc1.wav", I + "Gong 1/gong_f.wav",
       I + "Slit Drum/LogDrumHi_MedM_v3_rr1_Sum.wav", I + "Slit Drum/LogDrumLo_MedM_v3_rr1_Sum.wav"]
    + [I + "Hi-Hat Cymbal/" + n + "_Mid.wav" for n in (
        "HiHat_HitC_v4_rr1", "HiHat_HitO_rr1", "HiHat_Close_rr1", "HiHat_HitLoose_rr1")]
    + [I + f"Vibraphone/Soft Mallets/Vibes_soft_{n}_v2_rr1_Main.wav" for n in (
        "F2", "A2", "C3", "E3", "G3", "B3", "D4", "F4", "A4", "C5", "E5")]
    + [f"Electrophones/TX81Z/FM Piano/FMPiano_{n}_vl2.wav" for n in (
        "C2", "E2", "G#2", "C3", "E3", "G#3", "C4", "E4", "G#4", "C5")]
    + ["Idiophones/Plucked Idiophones/Kalimba, Kenya/Mbira6_Normal_MainSpirit_" + n + "_vl3_rr2.wav" for n in (
        "B2_k8", "C#3_k7", "D#3_k6", "F#3_k5", "G#3_k4", "B3_k3", "C#4_k2", "D#4_k13", "F#4_k14", "A4_k1", "B4_k15")]
    # second set of kits
    + [f"Chordophones/Zithers/Grand Piano, Kawai/Sustains/GPiano_sus_{n}_v3_rr1_Player.wav" for n in (
        "C1", "C2", "E2", "G#2", "C3", "E3", "G#3", "C4", "E4", "G#4", "C5")]
    + [f"Chordophones/Composite Chordophones/Concert Harp/KSHarp_{n}_mf1.wav" for n in (
        "D2", "A2", "E3", "G3", "B3", "D4", "F4", "A4", "C5", "E5", "G5")]
    + [f"Aerophones/Reed Aerophones/Tenor Saxophone/Non-Vibrato/BrettTenor_NV_Main_{n}_vl2_rr1.wav" for n in (
        "C3", "D3", "E3", "F#3", "G#3", "A#3", "C4", "D4", "E4")]
    + ["Aerophones/Reed Aerophones/Tenor Saxophone/Staccato/BrettTenor_Staccato_Main_" + n + ".wav" for n in (
        "C3_vl2_rr4", "D3_vl2_rr5", "E3_vl2_rr3", "F#3_vl2_rr6", "G#3_vl2_rr1", "A#3_vl2_rr4", "C4_vl2_rr3", "D4_vl2_rr2")]
    + [f"Electrophones/TX81Z/Clavisynth/Clavisynth_{n}_vl2.wav" for n in (
        "C1", "E1", "G#1", "C2", "E2", "G#2", "C3", "E3", "G#3", "C4")]
    + [M + f"Timpani 1/Hit/Timpani{n}_Hit_v4_rr1_Sum.wav" for n in (1, 3, 5)]
    + [M + "Timpani 1/Roll/Timpani1_Roll_v5_rr1_Sum.wav", M + "Bass Drum 2/bassdrum_hit_ff.wav"]
    + [I + "Anvil/Anvil_Hit1_v3_rr1_Mid.wav", I + "Anvil/Anvil_Hit2_v3_rr1_Mid.wav",
       I + "Brake Drum/BrakeDrum1_Hammer_v3_rr1_Mid.wav", I + "Brake Drum/BrakeDrum2_Hammer3_v3_rr1_Mid.wav",
       I + "Tubular Bells 1/chimes_C3_f_rr1.wav", I + "Tubular Bells 1/chimes_D3_ff_rr1.wav",
       I + "Suspended Cymbal 1/susCymb1_cresc_2s.wav", I + "Suspended Cymbal 1/susCymb1_hit_fff1.wav",
       I + "Suspended Cymbal 1/susCymb1_scrape_1.wav", I + "Gong 1/gong_fff.wav",
       "Aerophones/Free Aerophones/Siren/Main_SirenWhistle-002.wav"]
    + [I + f"Marimba/Marimba_hit_Outrigger_{n}_med_01.wav" for n in ("C2", "G2", "F3", "C4", "G4", "B4")]
    + [I + f"Glockenspiel/glock_medium_{n}_01.wav" for n in ("C5", "G5", "C6", "G6")]
)


def jobs():
    for drum, name in VIRT_HITS:
        for mic in MICS:
            rel = f"{mic}/{drum}/{mic}_{name}.flac"
            yield VIRT + urllib.parse.quote(rel), CACHE / "virt" / rel
    for rel in VCSL_FILES:
        yield VCSL + urllib.parse.quote(rel), CACHE / "vcsl" / rel


def get(job):
    url, dest = job
    if dest.exists() and dest.stat().st_size > 0:
        return None
    dest.parent.mkdir(parents=True, exist_ok=True)
    try:
        with urllib.request.urlopen(url, timeout=120) as r:
            data = r.read()
        dest.write_bytes(data)
        return None
    except Exception as e:  # noqa: BLE001
        return f"{url}: {e}"


if __name__ == "__main__":
    all_jobs = list(jobs())
    with ThreadPoolExecutor(8) as ex:
        errors = [e for e in ex.map(get, all_jobs) if e]
    print(f"{len(all_jobs) - len(errors)}/{len(all_jobs)} files in {CACHE}")
    for e in errors:
        print("FAILED", e)
    sys.exit(1 if errors else 0)
