// SPDX-License-Identifier: GPL-2.0-or-later
//! Answers no to every function that a program links and that Lumo has nothing behind so far: what is
//! left of the decoder beside `decoder`, speech, PlayReady, and the ways to the sealed part of the chip,
//! which no program gets. A program then finds no protection, never a half working one. Each function
//! says once that it was asked for. Widevine is in `cast/src/licence.rs` and `orders`.
//!
//! The names are those that the two programs ask for. Most of the maker's functions answer 0 for
//! "done", so this gives `FAILED`. Those that would give an address give none, because a program takes
//! any other number for one.
use crate::{FAILED, say};
use std::ffi::c_void;
use std::sync::Once;

macro_rules! refuse {
    ($($name:ident)*) => {$(
        #[unsafe(no_mangle)]
        extern "C" fn $name() -> i32 {
            static ONCE: Once = Once::new();
            ONCE.call_once(|| say(concat!("refused: ", stringify!($name))));
            FAILED
        }
    )*};
}

// The app manager, only for Netflix.
refuse! {
    AmApp_GetSystemAppName AmApp_SendEvent
}

// Facts about the TV, only for Netflix.
refuse! {
    Dsl_SYS_ByPassMEMC Dsl_SYS_GetFriendlyName Dsl_SYS_UpdateAppStatus
    Dsl_SYS_ZOOM_SetAvailableSectors Dsl_ULI_GenNFCredential
}

// The decoder: a second sound beside the film's, and numbers for the maker's own tests.
refuse! {
    Tplf_TDP_AudioES_Remained Tplf_TDP_Buffer_Remained Tplf_TDP_Exit
    Tplf_TDP_GetDecoderStatistics Tplf_TDP_GetFreeAudioClipCh Tplf_TDP_Init Tplf_TDP_SetAudio
    Tplf_TDP_SetVolume
}

// Which source the picture and the sound come from.
refuse! {
    Tplf_CONMGR_Exit Tplf_CONMGR_GetCurAudioSrc Tplf_CONMGR_Init Tplf_CONMGR_SwitchSource
    Tplf_CONMGR_SwitchSourceSync
}

// The picture and the sound.
refuse! {
    Tplf_ACTRL_Exit Tplf_ACTRL_Init Tplf_VCTRL_EnableSeamless Tplf_VCTRL_Exit
    Tplf_VCTRL_GetDTVMode Tplf_VCTRL_Init Tplf_VCTRL_InstallCallback Tplf_VCTRL_SetOSDFreeRun
}

// The clock of a film. `decoder` answers what it says.
refuse! {
    Tplf_AV_Exit Tplf_AV_Init
}

// The network.
refuse! {
    Tplf_NET_GetIfaceMacAddress
}

// The keys, only for Netflix.
refuse! {
    Tplf_SETUP_Exit Tplf_SETUP_Init Tplf_SETUP_KeyDisable Tplf_SETUP_KeyEnable
}

// Speech.
refuse! {
    Tplf_TTS_Call Tplf_TTS_Exit Tplf_TTS_Init Tplf_TTS_InstallCallback
    Tplf_TTS_UninstallCallback
}

// Only for Netflix.
refuse! {
    TriHidtvRegMap Trid_Util_System
}

// Only used with a converter, and there is none.
refuse! {
    Trid_CodecUtil_ConvPushBuffer
}

// Only for Netflix.
refuse! {
    trid_base64_encode
}

// PlayReady.
refuse! {
    DRM_HDR_GetHeaderVersion DRM_UTL_DemoteUNICODEtoASCII
    DRM_UTL_GetZuluTimeFromStringAsUI64 Drm_CommitSecureStop Drm_Content_SetProperty
    Drm_DeleteKeyStore Drm_DeleteSecureStore Drm_GetKeyStoreHash Drm_GetSecureStop
    Drm_GetSecureStopIds Drm_GetSecureStoreHash Drm_Initialize
    Drm_LicenseAcq_CancelChallenge_Netflix Drm_LicenseAcq_GenerateChallenge
    Drm_LicenseAcq_GenerateChallenge_Netflix Drm_LicenseAcq_GetLdlSessionsLimit_Netflix
    Drm_LicenseAcq_ProcessResponse Drm_LicenseAcq_ProcessResponse_Netflix
    Drm_Platform_Initialize Drm_Platform_Uninitialize Drm_Reader_Bind Drm_Reader_Bind_Netflix
    Drm_Reader_Commit Drm_Reader_Decrypt Drm_Reader_DecryptOpaque Drm_Reader_InitDecrypt
    Drm_Reader_QueryDecryptContext Drm_Reader_Unbind Drm_Reinitialize Drm_ResetSecureStops
    Drm_Revocation_SetBuffer Drm_SecureClock_GetValue Drm_StoreMgmt_CleanupStore
    Drm_StoreMgmt_DeleteLicenses Drm_SupportSecureStop Drm_TurnSecureStop Drm_Uninitialize
    Oem_RegisterAES128ECBEncryptFunc Oem_RegisterGetSetCredentialFunc
    Oem_RegisterGetUniqueSerialNumberFunc
}

// The sealed part of the chip and the ways to it.
refuse! {
    armorgate_authenticate_and_load_xtask armorgate_close armorgate_open
    armorgate_register_notifier armorgate_unload_xtask armorgate_unregister_notifier
}
refuse! {
    channel_get_command channel_lookup channel_send_command
}
refuse! {
    gbus_close gbus_open llad_close llad_open
}
refuse! {
    Trid_Util_CPUComm_Convert2PhyAddr Trid_Util_CPUComm_DeInit Trid_Util_CPUComm_Free
    Trid_Util_CPUComm_Init
}

macro_rules! nothing {
    ($($name:ident)*) => {$(
        #[unsafe(no_mangle)]
        extern "C" fn $name(_: usize) -> *mut c_void {
            std::ptr::null_mut()
        }
    )*};
}
// Memory.
nothing! {
    Oem_MemAlloc Trid_Util_CPUComm_Malloc
}
// Settings of the original in a file, only for Netflix. 0 is the no of all five.
nothing! {
    Trid_Util_XmlParser_Create Trid_Util_XmlParser_FreeStringArray Trid_Util_XmlParser_GetNode
    Trid_Util_XmlParser_GetString Trid_Util_XmlParser_Release
}

/// Two texts of PlayReady: where its store is, and what it calls itself. There is no store. Netflix's
/// program writes both while it starts, so they are not constants, and nobody here reads them.
#[unsafe(no_mangle)]
static mut g_dstrDrmPath: [usize; 4] = [0; 4];
#[unsafe(no_mangle)]
static mut g_dstrReqTagPlayReadyClientVersionData: [usize; 4] = [0; 4];

/// The programs also clear memory of their own with this one.
#[unsafe(no_mangle)]
unsafe extern "C" fn DRMCRT_memset(at: *mut u8, value: i32, count: usize) -> *mut u8 {
    // SAFETY: the program passes its own memory and the size of it.
    unsafe { at.write_bytes(value as u8, count) };
    at
}
