// SPDX-License-Identifier: GPL-2.0-or-later
//! Stands in for the four libraries that this browser links and that Lumo gives it nothing of:
//! FairPlay, PlayReady, Widevine's and the maker's messages between programs. Every call that can
//! say so fails. A service then finds no protected playback, never a half working one.
//!
//! The names are those that the browser asks for. A constructor or destructor of C++ returns its
//! object on this processor, so those give their argument back.

/// PlayReady's answer for "it did not work" (`DRM_E_FAIL`).
const DRM_FAILED: u32 = 0x8000_4005;

macro_rules! refuse {
    ($answer:expr; $($name:ident = $symbol:literal;)*) => {$(
        #[unsafe(export_name = $symbol)]
        extern "C" fn $name() -> u32 {
            $answer
        }
    )*};
}
macro_rules! keep_object {
    ($($name:ident = $symbol:literal;)*) => {$(
        #[unsafe(export_name = $symbol)]
        extern "C" fn $name(this: usize) -> usize {
            this
        }
    )*};
}

/// PlayReady's store would be in this folder. There is none.
#[unsafe(export_name = "g_dstrDrmPath")]
static DRM_PATH: [usize; 4] = [0; 4];

/// PlayReady's own way to get memory. It gets none.
#[unsafe(export_name = "Oem_MemAlloc")]
extern "C" fn alloc() -> usize {
    0
}

// FairPlay.
refuse! { 0;
    refused_0 = "_ZN10FpsCryptor15transformBufferEPhjN8fairplay16EncryptionSchemeERNS1_15EncryptedRangesE";
    refused_1 = "_ZN11FairPlayCdm10initializeEv";
    refused_2 = "_ZN11FairPlayCdm11loadSessionEN8fairplay11SessionTypeERKNSt3__112basic_stringIcNS2_11char_traitsIcEENS2_9allocatorIcEEEENS2_8functionIFvSA_EEENSB_IFvNS0_9ErrorTypeEjSA_EEE";
    refused_3 = "_ZN11FairPlayCdm12closeSessionERKNSt3__112basic_stringIcNS0_11char_traitsIcEENS0_9allocatorIcEEEENS0_8functionIFvvEEENS9_IFvN8fairplay9ErrorTypeEjS8_EEE";
    refused_4 = "_ZN11FairPlayCdm12setCallbacksERKNSt3__18functionIFvRKNS0_12basic_stringIcNS0_11char_traitsIcEENS0_9allocatorIcEEEEN8fairplay11MessageTypeERKNS0_6vectorIhNS5_IhEEEEEEERKNS1_IFvS9_EEERKNS1_IFvS9_bNSC_INS0_10unique_ptrINSA_14KeyInformationENS0_14default_deleteISQ_EEEENS5_IST_EEEEEEERKNS1_IFvS9_xEEE";
    refused_5 = "_ZN11FairPlayCdm13createSessionEN8fairplay11SessionTypeE";
    refused_6 = "_ZN11FairPlayCdm13removeSessionERKNSt3__112basic_stringIcNS0_11char_traitsIcEENS0_9allocatorIcEEEENS0_8functionIFvvEEENS9_IFvN8fairplay9ErrorTypeEjS8_EEE";
    refused_7 = "_ZN11FairPlayCdm13updateSessionERKNSt3__112basic_stringIcNS0_11char_traitsIcEENS0_9allocatorIcEEEERKNS0_6vectorIhNS4_IhEEEENS0_8functionIFvvEEENSE_IFvN8fairplay9ErrorTypeEjS8_EEE";
    refused_8 = "_ZN11FairPlayCdm15generateRequestERKNSt3__112basic_stringIcNS0_11char_traitsIcEENS0_9allocatorIcEEEEN8fairplay15EmeInitDataTypeERKNS0_6vectorIhNS4_IhEEEENS0_8functionIFvS8_EEENSG_IFvvEEENSG_IFvNS9_9ErrorTypeEjS8_EEE";
    refused_9 = "_ZN11FairPlayCdm20setServerCertificateERKNSt3__16vectorIhNS0_9allocatorIhEEEE";
    refused_10 = "_ZN8fairplay15EncryptedRanges12addSubsampleEjj";
    refused_11 = "_ZN8fairplay15EncryptedRanges5clearEv";
    refused_12 = "_ZNK10FpsCryptor10cryptor_idEv";
    refused_13 = "_ZNK10FpsCryptor8movie_idEv";
    refused_14 = "_ZNK11FairPlayCdm10getCryptorERKNSt3__112basic_stringIcNS0_11char_traitsIcEENS0_9allocatorIcEEEE";
}

// FairPlay.
keep_object! {
    refused_15 = "_ZN11FairPlayCdmC1Ev";
    refused_16 = "_ZN11FairPlayCdmD1Ev";
    refused_17 = "_ZN8fairplay14KeyInformationD1Ev";
    refused_18 = "_ZN8fairplay15EncryptedRangesC1Ev";
    refused_19 = "_ZN8fairplay15EncryptedRangesD1Ev";
}

// PlayReady.
refuse! { DRM_FAILED;
    refused_20 = "DRMCRT_memcmp";
    refused_21 = "DRM_UTL_GuidToString";
    refused_22 = "Drm_CommitSecureStop";
    refused_23 = "Drm_Content_SetProperty";
    refused_24 = "Drm_GetSecureStop";
    refused_25 = "Drm_GetSecureStopIds";
    refused_26 = "Drm_Initialize";
    refused_27 = "Drm_LicenseAcq_GenerateChallenge";
    refused_28 = "Drm_LicenseAcq_GenerateChallenge_Netflix";
    refused_29 = "Drm_LicenseAcq_ProcessResponse";
    refused_30 = "Drm_LicenseAcq_ProcessResponse_Netflix";
    refused_31 = "Drm_Reader_Bind";
    refused_32 = "Drm_Reader_Bind_Netflix";
    refused_33 = "Drm_Reader_Close";
    refused_34 = "Drm_Reader_Commit";
    refused_35 = "Drm_Reader_Unbind";
    refused_36 = "Drm_Reinitialize";
    refused_37 = "Drm_Revocation_SetBuffer";
    refused_38 = "Drm_TurnSecureStop";
    refused_39 = "Drm_Uninitialize";
    refused_41 = "Oem_MemFree";
}

// Widevine.
refuse! { 1;
    refused_42 = "_oecc01";
    refused_43 = "_oecc02";
    refused_44 = "_oecc04";
    refused_45 = "_oecc06";
    refused_46 = "_oecc07";
    refused_47 = "_oecc09";
    refused_48 = "_oecc10";
    refused_49 = "_oecc11";
    refused_50 = "_oecc12";
    refused_51 = "_oecc13";
    refused_52 = "_oecc14";
    refused_53 = "_oecc16";
    refused_54 = "_oecc17";
    refused_55 = "_oecc18";
    refused_56 = "_oecc19";
    refused_57 = "_oecc21";
    refused_58 = "_oecc22";
    refused_59 = "_oecc23";
    refused_60 = "_oecc24";
    refused_61 = "_oecc25";
    refused_62 = "_oecc26";
    refused_63 = "_oecc27";
    refused_64 = "_oecc28";
    refused_65 = "_oecc29";
    refused_66 = "_oecc30";
    refused_67 = "_oecc31";
    refused_68 = "_oecc32";
    refused_69 = "_oecc33";
    refused_70 = "_oecc34";
    refused_71 = "_oecc35";
    refused_72 = "_oecc36";
}

// Ipc.
refuse! { 0;
    refused_73 = "_ZN12MessageQueue13push_internalEPhjb";
    refused_74 = "_ZN6Broker10initializeERKNSt3__112basic_stringIcNS0_11char_traitsIcEENS0_9allocatorIcEEEEi";
    refused_75 = "_ZN6Broker15connectToServerERKNSt3__112basic_stringIcNS0_11char_traitsIcEENS0_9allocatorIcEEEEi";
    refused_76 = "_ZN6Broker17getTypeIDForTopicERKNSt3__112basic_stringIcNS0_11char_traitsIcEENS0_9allocatorIcEEEE";
    refused_77 = "_ZN6Broker3popEilNSt3__16chrono8durationIxNS0_5ratioILx1ELx1000EEEEE";
    refused_78 = "_ZN6Broker4stopEv";
    refused_79 = "_ZN7MessageINSt3__112basic_stringIcNS0_11char_traitsIcEENS0_9allocatorIcEEEEE12outputBufferEv";
    refused_80 = "_ZNK7MessageINSt3__112basic_stringIcNS0_11char_traitsIcEENS0_9allocatorIcEEEEE10outputSizeEv";
}

// Ipc.
keep_object! {
    refused_81 = "_ZN6BrokerC1Ev";
    refused_82 = "_ZN6BrokerD1Ev";
    refused_83 = "_ZN7MessageINSt3__112basic_stringIcNS0_11char_traitsIcEENS0_9allocatorIcEEEEEC1EONS0_10unique_ptrIA_hNS0_14default_deleteIS9_EEEE";
    refused_84 = "_ZN8_MessageC2EOS_";
    refused_85 = "_ZN8_MessageC2Ej";
    refused_86 = "_ZN8_MessageD2Ev";
}
