//! Node-to-Node handshake version data.
//!
//! The N2N version data is a CBOR array of 4 elements (for v11+):
//!   [networkMagic, diffusionMode, peerSharing, query]

use std::collections::BTreeMap;

use super::VersionTable;

/// N2N protocol version numbers currently supported.
pub const VERSION_V14: u64 = 14;
pub const VERSION_V15: u64 = 15;
pub const VERSION_V16: u64 = 16;

/// Well-known network magic values.
pub const MAINNET_MAGIC: u64 = 764824073;
pub const TESTNET_MAGIC: u64 = 1097911063;
pub const PREVIEW_MAGIC: u64 = 2;
pub const PREPROD_MAGIC: u64 = 1;

/// Parsed N2N version data.
///
/// The wire form is a CBOR array `[networkMagic, diffusionMode, peerSharing,
/// query]`, optionally followed by one trailing boolean (`v16_flag`, the
/// node's `perasSupport`).
///
/// Which version carries the trailing boolean depends on the peer's build:
/// the Leios prototype (up to rc-2026w48) sends and expects it on v16, while
/// the `leios-main` builds (rc-2026w49 onwards, as upstream ouroboros-network)
/// carry it only from v17 and REJECT a 5-element v16 entry with `invalid
/// encoding for perasSupport given the version NodeToNodeV_16`. We therefore
/// propose the 4-element form unless the caller asks for the flag, and when
/// answering we mirror the shape the client sent.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VersionData {
    pub network_magic: u64,
    /// True = initiator-only mode, False = initiator-and-responder.
    pub initiator_only_diffusion_mode: bool,
    /// 0 or 1: whether this node will run the PeerSharing protocol.
    pub peer_sharing: u8,
    /// True = query mode (send all supported versions and terminate).
    pub query: bool,
    /// Trailing `perasSupport` boolean. `Some(_)` selects the 5-element
    /// encoding; `None` selects the 4-element encoding, so 4-element params
    /// round-trip byte-for-byte. Set it to `Some(false)` only to talk to a
    /// prototype (pre-w49) peer as the initiator; see the type-level note.
    pub v16_flag: Option<bool>,
}

impl VersionData {
    /// Encode to CBOR bytes (for inclusion in the version table).
    pub fn encode(&self) -> Vec<u8> {
        minicbor::to_vec(self).expect("VersionData encoding cannot fail")
    }

    /// Decode from CBOR bytes.
    pub fn decode(bytes: &[u8]) -> Result<Self, String> {
        minicbor::decode(bytes).map_err(|e| format!("failed to decode N2N version data: {e}"))
    }
}

impl minicbor::Encode<()> for VersionData {
    fn encode<W: minicbor::encode::Write>(
        &self,
        e: &mut minicbor::Encoder<W>,
        _ctx: &mut (),
    ) -> Result<(), minicbor::encode::Error<W::Error>> {
        // The optional trailing boolean is `perasSupport`.
        match self.v16_flag {
            Some(flag) => {
                e.array(5)?;
                e.u64(self.network_magic)?;
                e.bool(self.initiator_only_diffusion_mode)?;
                e.u8(self.peer_sharing)?;
                e.bool(self.query)?;
                e.bool(flag)?;
            }
            None => {
                e.array(4)?;
                e.u64(self.network_magic)?;
                e.bool(self.initiator_only_diffusion_mode)?;
                e.u8(self.peer_sharing)?;
                e.bool(self.query)?;
            }
        }
        Ok(())
    }
}

impl<'a> minicbor::Decode<'a, ()> for VersionData {
    fn decode(
        d: &mut minicbor::Decoder<'a>,
        _ctx: &mut (),
    ) -> Result<Self, minicbor::decode::Error> {
        let len = d.array()?.ok_or_else(|| {
            minicbor::decode::Error::message("expected definite-length array for version data")
        })?;

        let network_magic = d.u64()?;
        let initiator_only_diffusion_mode = d.bool()?;

        // v7-v10 only have 2 fields; v11-v15 have 4; v16 appends a 5th boolean.
        let (peer_sharing, query) = if len >= 4 {
            (d.u8()?, d.bool()?)
        } else {
            (0, false)
        };
        let v16_flag = if len >= 5 { Some(d.bool()?) } else { None };

        Ok(Self {
            network_magic,
            initiator_only_diffusion_mode,
            peer_sharing,
            query,
            v16_flag,
        })
    }
}

/// The versions this node supports, ascending.
pub const SUPPORTED_VERSIONS: &[u64] = &[VERSION_V14, VERSION_V15, VERSION_V16];

/// Build a version table proposing all supported versions with the given
/// parameters. Every version uses the 4-element encoding, except that v16
/// carries the trailing boolean when `data.v16_flag` is set (pre-w49 peers).
pub fn version_table(data: &VersionData) -> VersionTable {
    version_table_for(data, SUPPORTED_VERSIONS)
}

/// Build a version table proposing exactly `versions` with the given
/// parameters. v16 carries the trailing `v16_flag` only when the caller set
/// it or `net_codec::set_leios_prototype_compat` is on; otherwise v16 uses the
/// 4-element form that rc-2026w49+ nodes require.
/// Every other version number is encoded in the 4-element form.
pub fn version_table_for(data: &VersionData, versions: &[u64]) -> VersionTable {
    let mut table = BTreeMap::new();
    for &v in versions {
        let entry = VersionData {
            v16_flag: if v == VERSION_V16 {
                data.v16_flag
                    .or(net_codec::leios_prototype_compat().then_some(false))
            } else {
                None
            },
            ..data.clone()
        };
        table.insert(v, entry.encode());
    }
    table
}

/// Standard N2N negotiation: find the highest common version, decode params,
/// check network magic matches. Returns the accepted version and negotiated
/// params, or a refuse reason.
///
/// `server_data` provides the server's own capabilities. Per the spec:
/// - diffusion mode = initiator-only if EITHER side proposes it (logical OR)
/// - peer sharing = inherited from remote (client)
/// - query = inherited from client
pub fn negotiate(
    client_versions: &VersionTable,
    server_data: &VersionData,
) -> Result<(u64, Vec<u8>), super::RefuseReason> {
    // Our supported versions.
    let our_versions: Vec<u64> = SUPPORTED_VERSIONS.to_vec();

    // Find highest common version.
    let common: Vec<u64> = our_versions
        .iter()
        .copied()
        .filter(|v| client_versions.contains_key(v))
        .collect();

    if common.is_empty() {
        return Err(super::RefuseReason::VersionMismatch(our_versions));
    }

    let best_version = *common.last().unwrap(); // safe: common is non-empty

    // Decode the client's params for the selected version.
    let client_params_bytes = &client_versions[&best_version];
    let client_data = VersionData::decode(client_params_bytes)
        .map_err(|e| super::RefuseReason::HandshakeDecodeError(best_version, e))?;

    // Check network magic.
    if client_data.network_magic != server_data.network_magic {
        return Err(super::RefuseReason::Refused(
            best_version,
            format!(
                "network magic mismatch: client={}, server={}",
                client_data.network_magic, server_data.network_magic
            ),
        ));
    }

    // Build negotiated version data per spec:
    // - diffusion mode = initiator-only if EITHER side proposes it (OR)
    // - peer sharing = inherited from remote (client)
    // - query = inherited from client
    // - v16_flag: only on v16, and only when the client sent it. Mirroring the
    //   client's shape answers a prototype (5-element) and a w49+ (4-element)
    //   initiator each in the form it can decode.
    let negotiated = VersionData {
        network_magic: server_data.network_magic,
        initiator_only_diffusion_mode: client_data.initiator_only_diffusion_mode
            || server_data.initiator_only_diffusion_mode,
        peer_sharing: client_data.peer_sharing,
        query: client_data.query,
        v16_flag: if best_version == VERSION_V16 {
            client_data.v16_flag
        } else {
            None
        },
    };

    Ok((best_version, negotiated.encode()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn version_data_round_trip() {
        let data = VersionData {
            network_magic: MAINNET_MAGIC,
            initiator_only_diffusion_mode: false,
            peer_sharing: 1,
            query: false,
            v16_flag: None,
        };
        let encoded = data.encode();
        let decoded = VersionData::decode(&encoded).unwrap();
        assert_eq!(data, decoded);
    }

    fn server_data(magic: u64) -> VersionData {
        VersionData {
            network_magic: magic,
            initiator_only_diffusion_mode: false,
            peer_sharing: 1,
            query: false,
            v16_flag: None,
        }
    }

    #[test]
    fn negotiate_success() {
        let client_data = VersionData {
            network_magic: MAINNET_MAGIC,
            initiator_only_diffusion_mode: false,
            peer_sharing: 1,
            query: false,
            v16_flag: None,
        };
        let client_table = version_table(&client_data);

        let (version, params) = negotiate(&client_table, &server_data(MAINNET_MAGIC)).unwrap();
        assert_eq!(version, VERSION_V16); // highest common
        let negotiated = VersionData::decode(&params).unwrap();
        assert_eq!(negotiated.network_magic, MAINNET_MAGIC);
        // A 4-element (w49+) proposal is answered in the 4-element form.
        assert_eq!(negotiated.v16_flag, None);
    }

    #[test]
    fn negotiate_mirrors_a_prototype_five_element_v16_proposal() {
        let client_table = version_table(&VersionData {
            v16_flag: Some(false),
            ..server_data(MAINNET_MAGIC)
        });
        let (version, params) = negotiate(&client_table, &server_data(MAINNET_MAGIC)).unwrap();
        assert_eq!(version, VERSION_V16);
        assert_eq!(
            VersionData::decode(&params).unwrap().v16_flag,
            Some(false)
        );
    }

    #[test]
    fn negotiate_downgrades_when_client_lacks_v16() {
        // A client that only offers v14/v15 must negotiate v15, and the
        // response must use the 4-element (v16_flag = None) encoding.
        let client_data = server_data(MAINNET_MAGIC);
        let client_table = version_table_for(&client_data, &[VERSION_V14, VERSION_V15]);

        let (version, params) = negotiate(&client_table, &server_data(MAINNET_MAGIC)).unwrap();
        assert_eq!(version, VERSION_V15);
        let negotiated = VersionData::decode(&params).unwrap();
        assert_eq!(negotiated.v16_flag, None);
    }

    #[test]
    fn negotiate_diffusion_mode_or() {
        // If client proposes initiator-only, negotiated should be true
        // even if server says false (logical OR per spec).
        let client_data = VersionData {
            network_magic: MAINNET_MAGIC,
            initiator_only_diffusion_mode: true,
            peer_sharing: 1,
            query: false,
            v16_flag: None,
        };
        let client_table = version_table(&client_data);

        let (_, params) = negotiate(&client_table, &server_data(MAINNET_MAGIC)).unwrap();
        let negotiated = VersionData::decode(&params).unwrap();
        assert!(negotiated.initiator_only_diffusion_mode);

        // If server proposes initiator-only but client doesn't, still true.
        let client_data2 = VersionData {
            network_magic: MAINNET_MAGIC,
            initiator_only_diffusion_mode: false,
            peer_sharing: 1,
            query: false,
            v16_flag: None,
        };
        let client_table2 = version_table(&client_data2);
        let server_initiator_only = VersionData {
            network_magic: MAINNET_MAGIC,
            initiator_only_diffusion_mode: true,
            peer_sharing: 1,
            query: false,
            v16_flag: None,
        };
        let (_, params2) = negotiate(&client_table2, &server_initiator_only).unwrap();
        let negotiated2 = VersionData::decode(&params2).unwrap();
        assert!(negotiated2.initiator_only_diffusion_mode);
    }

    #[test]
    fn negotiate_magic_mismatch() {
        let client_data = VersionData {
            network_magic: MAINNET_MAGIC,
            initiator_only_diffusion_mode: false,
            peer_sharing: 1,
            query: false,
            v16_flag: None,
        };
        let client_table = version_table(&client_data);

        let result = negotiate(&client_table, &server_data(TESTNET_MAGIC));
        assert!(matches!(
            result,
            Err(super::super::RefuseReason::Refused(_, _))
        ));
    }

    #[test]
    fn negotiate_no_common_version() {
        let mut client_table = BTreeMap::new();
        let data = VersionData {
            network_magic: MAINNET_MAGIC,
            initiator_only_diffusion_mode: false,
            peer_sharing: 1,
            query: false,
            v16_flag: None,
        };
        client_table.insert(99, data.encode()); // unsupported version

        let result = negotiate(&client_table, &server_data(MAINNET_MAGIC));
        assert!(matches!(
            result,
            Err(super::super::RefuseReason::VersionMismatch(_))
        ));
    }

    #[test]
    fn version_data_v7_v10_format_decode() {
        // v7-v10 used only 2 fields: [magic, diffusionMode].
        // Our decoder should handle this gracefully.
        let v10_cbor = minicbor::to_vec((MAINNET_MAGIC, false)).unwrap();
        let decoded = VersionData::decode(&v10_cbor).unwrap();
        assert_eq!(decoded.network_magic, MAINNET_MAGIC);
        assert!(!decoded.initiator_only_diffusion_mode);
        assert_eq!(decoded.peer_sharing, 0); // default
        assert!(!decoded.query); // default
        assert_eq!(decoded.v16_flag, None);
    }

    #[test]
    fn version_data_all_fields_set() {
        let data = VersionData {
            network_magic: PREPROD_MAGIC,
            initiator_only_diffusion_mode: true,
            peer_sharing: 1,
            query: true,
            v16_flag: None,
        };
        let encoded = data.encode();
        let decoded = VersionData::decode(&encoded).unwrap();
        assert_eq!(decoded, data);
    }

    #[test]
    fn version_data_decode_from_live_bytes() {
        // The exact bytes the server returned for V15 params:
        // [764824073, false, 0, false]
        let live_bytes: &[u8] = &[0x84, 0x1a, 0x2d, 0x96, 0x4a, 0x09, 0xf4, 0x00, 0xf4];
        let decoded = VersionData::decode(live_bytes).unwrap();
        assert_eq!(decoded.network_magic, MAINNET_MAGIC);
        assert!(!decoded.initiator_only_diffusion_mode);
        assert_eq!(decoded.peer_sharing, 0);
        assert!(!decoded.query);
        assert_eq!(decoded.v16_flag, None);
    }

    #[test]
    fn version_data_v16_exact_wire_bytes() {
        // Byte-for-byte match against params captured live from a v16-capable
        // node on the Leios dev testnet (magic=164, initOnly=false,
        // peerSharing=1, query=false, v16_flag=false).
        let v4 = VersionData {
            network_magic: 164,
            initiator_only_diffusion_mode: false,
            peer_sharing: 1,
            query: false,
            v16_flag: None,
        };
        let v16 = VersionData {
            v16_flag: Some(false),
            ..v4.clone()
        };
        // 4-element form for v14/v15, 5-element form for v16.
        assert_eq!(v4.encode(), vec![0x84, 0x18, 0xa4, 0xf4, 0x01, 0xf4]);
        assert_eq!(v16.encode(), vec![0x85, 0x18, 0xa4, 0xf4, 0x01, 0xf4, 0xf4]);
    }

    #[test]
    fn version_data_v16_round_trip() {
        let data = VersionData {
            network_magic: MAINNET_MAGIC,
            initiator_only_diffusion_mode: true,
            peer_sharing: 1,
            query: false,
            v16_flag: Some(true),
        };
        let decoded = VersionData::decode(&data.encode()).unwrap();
        assert_eq!(decoded, data);
        assert_eq!(decoded.v16_flag, Some(true));
    }

    #[test]
    fn version_data_invalid_cbor() {
        let bad = &[0xFF, 0xFF];
        assert!(VersionData::decode(bad).is_err());
    }

    #[test]
    fn version_table_has_ascending_keys() {
        let data = VersionData {
            network_magic: MAINNET_MAGIC,
            initiator_only_diffusion_mode: false,
            peer_sharing: 0,
            query: false,
            v16_flag: None,
        };
        let table = version_table(&data);
        let keys: Vec<u64> = table.keys().copied().collect();
        assert_eq!(keys, vec![14, 15, 16]); // ascending order

        // Unset v16_flag: every version uses the 4-element form (w49+).
        assert_eq!(table[&VERSION_V14].len(), table[&VERSION_V15].len());
        assert_eq!(table[&VERSION_V16].len(), table[&VERSION_V14].len());

        // v16_flag set: only v16 grows the trailing boolean (pre-w49 peers).
        let legacy = version_table(&VersionData {
            v16_flag: Some(false),
            ..data
        });
        assert_eq!(legacy[&VERSION_V15].len(), table[&VERSION_V15].len());
        assert_eq!(legacy[&VERSION_V16].len(), table[&VERSION_V16].len() + 1);
    }

    #[test]
    fn version_table_for_subset() {
        let data = server_data(MAINNET_MAGIC);
        let table = version_table_for(&data, &[VERSION_V15, VERSION_V16]);
        let keys: Vec<u64> = table.keys().copied().collect();
        assert_eq!(keys, vec![15, 16]);
        // With v16_flag unset, neither entry carries the trailing boolean.
        assert_eq!(
            VersionData::decode(&table[&VERSION_V15]).unwrap().v16_flag,
            None
        );
        assert_eq!(
            VersionData::decode(&table[&VERSION_V16]).unwrap().v16_flag,
            None
        );
    }
}
