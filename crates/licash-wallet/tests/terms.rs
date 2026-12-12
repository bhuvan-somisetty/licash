//! The terms swap providers answer, kept for quotes: bounded however many
//! providers a wallet asks and however large their answers are.

use std::sync::{
    atomic::{AtomicBool, AtomicUsize, Ordering},
    Arc,
};

use licash::spend::ChainProfile;
use licash_api::{swaps::Info, Fee, Problem};
use licash_wallet::{Error, Msat, Response, Transport, Wallet, TERMS_FRESH, TERMS_MAX_BYTES};

struct Providers {
    info: Info,
    pad: AtomicUsize,
    refuse: AtomicBool,
}

struct Mute;

impl Transport for Mute {
    async fn request(&self, _: &str, _: Option<Vec<u8>>) -> Result<Response, String> {
        Err("no answer".to_owned())
    }
}

#[derive(Clone)]
struct Link(Arc<Providers>);

impl Transport for Link {
    fn request(
        &self,
        url: &str,
        _: Option<Vec<u8>>,
    ) -> impl std::future::Future<Output = Result<Response, String>> + Send {
        let providers = self.0.clone();
        let host = url
            .strip_prefix("http://p")
            .and_then(|h| h.split('.').next());
        let n: u32 = host.and_then(|h| h.parse().ok()).unwrap();
        async move {
            if providers.refuse.load(Ordering::Relaxed) {
                let problem = Problem::invalid("no terms today");
                let body = serde_json::to_vec(&problem).unwrap();
                return Ok(Response { status: 400, body });
            }
            let mut info = providers.info.clone();
            info.margin = n;
            let pad = providers.pad.load(Ordering::Relaxed);
            if pad > 0 {
                info.features.push("x".repeat(pad));
            }
            let body = serde_json::to_vec(&info).unwrap();
            Ok(Response { status: 200, body })
        }
    }
}

fn url(n: u32) -> String {
    format!("http://p{n}.test")
}

struct Eco {
    providers: Arc<Providers>,
    client: Wallet<Link>,
    _dir: tempfile::TempDir,
}

impl Eco {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let owner = Wallet::create(
            &dir.path().join("provider.sqlite"),
            &[0x50; 32],
            ChainProfile::Core30DefaultRegtest,
            Mute,
        )
        .unwrap();
        let info = Info {
            address: owner.address(),
            fee: Fee {
                base: Msat::sats(1),
                ppm: 0,
            },
            min: Msat::sats(1),
            max: Msat::sats(0),
            margin: 0,
            hubs: Vec::new(),
            nostr: None,
            chain: None,
            lightning: None,
            donations: None,
            receive: None,
            deposits: None,
            features: Vec::new(),
        };
        let providers = Arc::new(Providers {
            info,
            pad: AtomicUsize::new(0),
            refuse: AtomicBool::new(false),
        });
        let client = Wallet::create(
            &dir.path().join("client.sqlite"),
            &[0x51; 32],
            ChainProfile::Core30DefaultRegtest,
            Link(providers.clone()),
        )
        .unwrap();
        Self {
            providers,
            client,
            _dir: dir,
        }
    }

    fn pad(&self, bytes: usize) {
        self.providers.pad.store(bytes, Ordering::Relaxed);
    }

    /// The bytes of the answer with `pad` bytes of padding.
    fn answer_len(&self, pad: usize) -> usize {
        let mut info = self.providers.info.clone();
        info.features.push("x".repeat(pad));
        serde_json::to_vec(&info).unwrap().len()
    }

    fn kept_margins(&self) -> Vec<u32> {
        let mut kept: Vec<u32> = (self.client.kept_providers().iter())
            .map(|i| i.margin)
            .collect();
        kept.sort_unstable();
        kept
    }
}

/// More providers than are kept: the oldest asked go, kept or not as
/// quotes read.
#[tokio::test]
async fn terms_kept_rotate_past_64_providers() {
    let eco = Eco::new();
    eco.client.keep_terms(TERMS_FRESH);
    for n in 0..70 {
        eco.client.provider_info(&url(n)).await.unwrap();
    }
    assert_eq!(eco.kept_margins(), (6..70).collect::<Vec<_>>());
    // Asked again, a provider is the newest: the oldest then goes.
    eco.client.provider_info(&url(6)).await.unwrap();
    eco.client.provider_info(&url(70)).await.unwrap();
    let kept = eco.kept_margins();
    assert_eq!(kept.len(), 64);
    assert!(kept.contains(&6) && kept.contains(&70) && !kept.contains(&7));
}

/// What is asked before terms are kept is bounded the same, and read once
/// they are.
#[tokio::test]
async fn terms_asked_ahead_are_bounded_while_none_are_kept() {
    let eco = Eco::new();
    for n in 0..100 {
        eco.client.provider_info(&url(n)).await.unwrap();
    }
    assert!(eco.client.kept_providers().is_empty());
    eco.client.keep_terms(TERMS_FRESH);
    assert_eq!(eco.kept_margins(), (36..100).collect::<Vec<_>>());
}

/// Large answers, none over the limit, are bounded by their bytes.
#[tokio::test]
async fn terms_kept_are_bounded_by_their_bytes() {
    let eco = Eco::new();
    eco.client.keep_terms(TERMS_FRESH);
    let pad = TERMS_MAX_BYTES - 1024;
    eco.pad(pad);
    let size = eco.answer_len(pad);
    for n in 0..64 {
        eco.client.provider_info(&url(n)).await.unwrap();
    }
    let kept = eco.kept_margins();
    assert!(kept.len() < 64, "{}", kept.len());
    assert!(kept.len() * size <= 4 * 1024 * 1024);
    assert_eq!(kept.last(), Some(&63));
    assert!(kept.windows(2).all(|w| w[1] == w[0] + 1));
}

/// An answer of more than the limit is unavailable, and forgets the terms
/// kept of the same provider; one of exactly the limit is kept.
#[tokio::test]
async fn an_oversized_answer_is_not_read_or_kept() {
    let eco = Eco::new();
    eco.client.keep_terms(TERMS_FRESH);
    eco.client.provider_info(&url(1)).await.unwrap();
    assert_eq!(eco.kept_margins(), vec![1]);
    let base = eco.answer_len(0);
    let limit_pad = TERMS_MAX_BYTES - base;
    assert_eq!(eco.answer_len(limit_pad), TERMS_MAX_BYTES);
    eco.pad(limit_pad + 1);
    match eco.client.provider_info(&url(1)).await {
        Err(Error::Unavailable { reason, .. }) => assert!(reason.contains("bytes"), "{reason}"),
        other => panic!("{other:?}"),
    }
    assert!(eco.client.kept_providers().is_empty());
    assert!(eco.client.provider_info(&url(2)).await.is_err());
    eco.pad(limit_pad);
    eco.client.provider_info(&url(3)).await.unwrap();
    assert_eq!(eco.kept_margins(), vec![3]);
}

/// Terms as providers usually answer are kept, and a refusal evicts them.
#[tokio::test]
async fn usual_terms_are_kept_and_a_refusal_forgets_them() {
    let eco = Eco::new();
    eco.client.keep_terms(TERMS_FRESH);
    eco.client.provider_info(&url(1)).await.unwrap();
    eco.client.provider_info(&url(2)).await.unwrap();
    assert_eq!(eco.kept_margins(), vec![1, 2]);
    eco.providers.refuse.store(true, Ordering::Relaxed);
    assert!(eco.client.provider_info(&url(1)).await.is_err());
    assert_eq!(eco.kept_margins(), vec![2]);
}

/// Providers asked to be learned of, not used, are kept nowhere, and are
/// read to the same limit.
#[tokio::test]
async fn providers_asked_unkept_are_not_kept_and_read_to_the_limit() {
    let eco = Eco::new();
    eco.client.keep_terms(TERMS_FRESH);
    for n in 0..70 {
        let info = eco.client.provider_info_unkept(&url(n)).await.unwrap();
        assert_eq!(info.margin, n);
    }
    assert!(eco.client.kept_providers().is_empty());
    eco.pad(TERMS_MAX_BYTES);
    let e = eco.client.provider_info_unkept(&url(1)).await.unwrap_err();
    assert!(matches!(e, Error::Unavailable { .. }), "{e}");
}
