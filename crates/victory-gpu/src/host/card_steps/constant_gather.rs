//! Snapshot a submission's disjoint constant-buffer ranges directly on the
//! card. Only 16 bytes per range (addresses and length) cross the bus.
//! The source and the snapshot remain in GPU memory for the original draws.
use super::*;

const SHADER: &str = r#"
#define RS "SRV(t0), SRV(t1), UAV(u0), RootConstants(num32BitConstants=1,b0)"
ByteAddressBuffer src : register(t0);
ByteAddressBuffer jobs : register(t1);
RWByteAddressBuffer dst : register(u0);
cbuffer Index : register(b0) { uint first; };
[RootSignature(RS)]
[numthreads(64,1,1)]
void main(uint3 group : SV_GroupID, uint lane : SV_GroupIndex) {
    uint3 job = jobs.Load3((first + group.x) * 16u);
    for (uint i = lane; i < job.z; i += 64u) {
        dst.Store(job.y + i * 4u, src.Load(job.x + i * 4u));
    }
}
"#;

static PASS: OnceLock<Option<send::Pass>> = OnceLock::new();

fn pass(host: &Host) -> Option<&'static send::Pass> {
    static START: std::sync::Once = std::sync::Once::new();
    START.call_once(|| {
        let device = host.device.clone();
        let _ = std::thread::Builder::new().name("victory-constant-gather".into()).spawn(move || {
            PASS.get_or_init(|| send::make_compute_pass(&device, SHADER, "victory: constant region gather"));
        });
    });
    PASS.get().and_then(Option::as_ref)
}

type Region<'a> = (&'a ID3D12Resource, u64, u64, u64);

/// Source is the card's copy of title memory. One group copies each span to
/// the same aligned snapshot used by the original CopyBufferRegion calls.
/// The CPU submits addresses, without reading or uploading those constants.
/// Called only for the first level of a dedicated internal command list.
/// Ranges and resources come from the same validated snapshot layout as the
/// ordinary copy path. On any failure nothing has been recorded.
pub(super) fn record(host: &Host, own: &Own, reads: &[Region<'_>], writes: &[Region<'_>]) -> bool {
    if reads.len() < 24 || reads.len() > 65535 || reads.iter().any(|&(_, src, dst, len)| {
        len == 0 || (src | dst | len) & 3 != 0 || src.saturating_add(len) > u32::MAX as u64
            || dst.saturating_add(len) > own.size.min(u32::MAX as u64)
    }) {
        return false;
    }
    let Some(pass) = pass(host) else { return false };
    let groups = || reads.chunk_by(|a, b| a.0.as_raw() == b.0.as_raw());
    if groups().any(|group| {
        // SAFETY: the source is a live resource held until its list lands.
        let desc = unsafe { group[0].0.GetDesc() };
        desc.Flags.contains(D3D12_RESOURCE_FLAG_DENY_SHADER_RESOURCE)
    }) {
        return false;
    }
    let Some((jobs, data)) = own.list.scratch((reads.len() * 16) as u64) else { return false };
    for (i, &(_, src, dst, len)) in reads.iter().enumerate() {
        // SAFETY: one 16-byte record per span in the mapped list allocation.
        unsafe { data.cast::<[u32; 4]>().add(i).write_unaligned([src as u32, dst as u32, (len / 4) as u32, 0]) };
    }
    let list = &own.list.list;
    let common = D3D12_RESOURCE_STATE_COMMON;
    let read = D3D12_RESOURCE_STATE_NON_PIXEL_SHADER_RESOURCE;
    let write = D3D12_RESOURCE_STATE_UNORDERED_ACCESS;
    let constants = D3D12_RESOURCE_STATE_COPY_SOURCE | D3D12_RESOURCE_STATE_VERTEX_AND_CONSTANT_BUFFER;
    // SAFETY: a dedicated open list, retained resources, whole aligned words.
    // The first barrier orders earlier title writes just as in record().
    // Disjoint destination spans may execute in parallel. The transition
    // out of UAV makes their results visible to the existing copies/draws.
    unsafe {
        crate::barstat::rb(list, &[global_uav(), transition(&own.between, common, write)]);
        list.SetComputeRootSignature(&pass.root);
        list.SetPipelineState(&pass.pso);
        list.SetComputeRootShaderResourceView(1, jobs);
        list.SetComputeRootUnorderedAccessView(2, own.between.GetGPUVirtualAddress());
        let mut first = 0u32;
        for group in groups() {
            let source = group[0].0;
            crate::barstat::rb(list, &[transition(source, common, read)]);
            list.SetComputeRootShaderResourceView(0, source.GetGPUVirtualAddress());
            list.SetComputeRoot32BitConstant(3, first, 0);
            list.Dispatch(group.len() as u32, 1, 1);
            crate::barstat::rb(list, &[transition(source, read, common)]);
            first += group.len() as u32;
        }
        crate::barstat::rb(list, &[transition(&own.between, write, constants)]);
        if !writes.is_empty() {
            // All reads are now visible in the snapshot. Destinations can
            // alias a source, so issue writes in their original list order.
            let mut destinations = Vec::<&ID3D12Resource>::new();
            for &(buffer, ..) in writes {
                if !destinations.iter().any(|other| other.as_raw() == buffer.as_raw()) {
                    destinations.push(buffer);
                }
            }
            let dest = D3D12_RESOURCE_STATE_COPY_DEST;
            let before: Vec<_> = destinations.iter().map(|buffer| transition(buffer, common, dest)).collect();
            let after: Vec<_> = destinations.iter().map(|buffer| transition(buffer, dest, common)).collect();
            crate::barstat::rb(list, &before);
            for &(buffer, to, from, len) in writes {
                list.CopyBufferRegion(buffer, to, &own.between, from, len);
            }
            crate::barstat::rb(list, &after);
        }
    }
    static USED: std::sync::Once = std::sync::Once::new();
    USED.call_once(|| tracing::info!(regions = reads.len(), "gathered constant regions on the GPU"));
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compute_gather_preserves_each_word_and_padding() {
        let Some(host) = host() else { return };
        PASS.get_or_init(|| send::make_compute_pass(&host.device, SHADER, "test: constant region gather"));
        let bytes = 8192usize;
        let (uploaded, map) = host.upload_buffer(bytes as u64).unwrap();
        let (src, dst, back) = (host.uav_buffer(bytes as u64).unwrap(), host.uav_buffer(bytes as u64).unwrap(), host.read_back_buffer(bytes as u64).unwrap());
        let bytes_in: Vec<u8> = (0..bytes).map(|i| ((i * 19 + i / 257) % 251) as u8).collect();
        // SAFETY: mapped upload allocation of exactly the requested size.
        unsafe { std::ptr::copy_nonoverlapping(bytes_in.as_ptr(), map, bytes) };
        let init = host.new_list().unwrap();
        let own = Own { list: host.new_list().unwrap(), between: dst, size: bytes as u64, back: None };
        // SAFETY: initialized upload, two live GPU buffers, bounded copies.
        unsafe {
            init.list.CopyBufferRegion(&src, 0, &uploaded, 0, bytes as u64);
            init.list.CopyBufferRegion(&own.between, 0, &uploaded, 0, bytes as u64);
            crate::barstat::rb(&init.list, &[transition(&src, D3D12_RESOURCE_STATE_COPY_DEST, D3D12_RESOURCE_STATE_COMMON),transition(&own.between, D3D12_RESOURCE_STATE_COPY_DEST, D3D12_RESOURCE_STATE_COMMON)]);
        }
        init.close();
        let reads: Vec<_> = (0..48u64).map(|i| (&src, ((47-i)*128)+4, i*128+12, 76)).collect();
        assert!(!record(host, &own, &[(&src, 1, 0, 4); 24], &[]));
        assert!(record(host, &own, &reads, &[(&src, 4, 12, 76)]));
        // SAFETY: the gather left the entire between buffer copy-readable.
        unsafe { own.list.list.CopyBufferRegion(&back, 0, &own.between, 0, bytes as u64) };
        own.list.close();
        host.execute(&[&init, &own.list]);
        let mut got = std::ptr::null_mut();
        // SAFETY: execution has finished and the readback holds these bytes.
        unsafe { back.Map(0, None, Some(&mut got)).unwrap() };
        let mut want = bytes_in.clone();
        for (_, src, dst, count) in reads {
            want[dst as usize..(dst+count) as usize].copy_from_slice(&bytes_in[src as usize..(src+count) as usize]);
        }
        // SAFETY: mapping remains valid until Unmap, after comparison.
        unsafe {
            assert_eq!(std::slice::from_raw_parts(got.cast::<u8>(), bytes), want);
            back.Unmap(0, None);
        }
    }
}
