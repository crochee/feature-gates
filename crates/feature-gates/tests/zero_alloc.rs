//! `try_parse` 成功路径与查询路径零堆分配的不变量测试。
//!
//! 文档声称「零堆分配：只用两个 `u64` 寄存器累积」，这里用计数分配器把它变成门禁。
//! 错误路径会分配（`Error` 持有 `String` / `Vec`），作为计数器的阳性对照——
//! 若计数器失效，阳性对照会失败，测试不会空转通过。

use std::alloc::{GlobalAlloc, Layout, System};
use std::sync::atomic::{AtomicUsize, Ordering};

use feature_gates::{FeatureGate, FeatureSet, Mask};

struct Counting;

static ALLOCS: AtomicUsize = AtomicUsize::new(0);

// SAFETY: 三个方法都原样转发给 `System`，布局与指针语义不变；仅额外做一次原子计数。
unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        ALLOCS.fetch_add(1, Ordering::Relaxed);
        // SAFETY: 原样转发给 `System`，布局不变。
        unsafe { System.alloc(layout) }
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        // SAFETY: 原样转发给 `System`，指针来自 `System`。
        unsafe { System.dealloc(ptr, layout) }
    }

    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
        ALLOCS.fetch_add(1, Ordering::Relaxed);
        // SAFETY: 原样转发给 `System`，指针来自 `System`。
        unsafe { System.realloc(ptr, layout, new_size) }
    }
}

#[global_allocator]
static GLOBAL: Counting = Counting;

/// 合成 set：8 个未锁定的 Feature，输入串对每一个都要改写位。
#[derive(Clone, Copy, FeatureSet)]
enum Bench {
    #[stage(Alpha)]
    A,
    #[stage(Beta)]
    B,
    #[stage(Alpha)]
    C,
    #[stage(Alpha)]
    D,
    #[stage(Alpha)]
    E,
    #[stage(Beta)]
    F,
    #[stage(Alpha)]
    G,
    #[stage(Alpha)]
    H,
}

const RAW: &str = "A=true,B=false,C=true,D=false,E=true,F=false,G=true,H=false";
const ROUNDS: usize = 10_000;

/// 单个测试函数：分配计数器是进程全局的，避免并行测试互相污染。
#[test]
fn parse_and_query_hot_paths_do_not_allocate() {
    // 独立线程：与 libtest 框架线程的输出缓冲分配隔离。
    let (err_allocs, hot_allocs) = std::thread::spawn(|| {
        let mut gate = FeatureGate::<Bench>::DEFAULT
            .with_overrides(RAW)
            .expect("warm-up");

        let err_before = ALLOCS.load(Ordering::Relaxed);
        let err = gate
            .with_overrides("Nope=true")
            .expect_err("unknown feature");
        let err_allocs = ALLOCS.load(Ordering::Relaxed) - err_before;
        drop(err);

        let before = ALLOCS.load(Ordering::Relaxed);
        for _ in 0..ROUNDS {
            gate = gate.with_overrides(RAW).expect("valid input");
        }
        let mut acc = 0usize;
        for _ in 0..ROUNDS {
            acc += gate.is_enabled(Bench::A) as usize;
            acc += gate.is_enabled_named("H").unwrap_or(false) as usize;
            acc += gate.known_features().count();
            acc += gate.any_enabled(Mask::of(Bench::B)) as usize;
        }
        std::hint::black_box(acc);
        (err_allocs, ALLOCS.load(Ordering::Relaxed) - before)
    })
    .join()
    .expect("worker thread");

    assert!(
        err_allocs > 0,
        "错误路径应当堆分配；计数器失效时本测试无意义"
    );
    assert_eq!(hot_allocs, 0, "成功解析与查询路径不应堆分配");
}
