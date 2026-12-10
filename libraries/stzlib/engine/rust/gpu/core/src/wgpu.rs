//! wgpu-native v29.0.1.1's C interface, as far as the stz_gpu group uses it: transcribed from the vendored
//! `vendor/wgpu/include/webgpu/webgpu.h` and `wgpu.h` at stzlib 9f08c4dec by a one-off script (its output
//! reviewed and kept as this source; nothing is generated at build time). Every name is the header's own. Each
//! enum and flag type is a plain integer of the header's width with ALL its values as constants (a C enum is an
//! `int`, 4 bytes); each struct is `#[repr(C)]` in the header's field order, and its `Default` is all zero bytes,
//! the Zig's `std.mem.zeroes`. The 71 functions are the fields of gpu.zig's `Fns`, resolved at run time by
//! `Fns::resolve` at the end of this file.

#![allow(non_camel_case_types, non_snake_case, non_upper_case_globals, clippy::upper_case_acronyms)]

use std::ffi::{c_char, c_int, c_void};

// ---- handles: pointers to opaque objects of wgpu-native ------------------------------------------------------------
#[repr(C)]
pub struct WGPUAdapterImpl {
    _opaque: [u8; 0],
}
pub type WGPUAdapter = *mut WGPUAdapterImpl;
#[repr(C)]
pub struct WGPUBindGroupImpl {
    _opaque: [u8; 0],
}
pub type WGPUBindGroup = *mut WGPUBindGroupImpl;
#[repr(C)]
pub struct WGPUBindGroupLayoutImpl {
    _opaque: [u8; 0],
}
pub type WGPUBindGroupLayout = *mut WGPUBindGroupLayoutImpl;
#[repr(C)]
pub struct WGPUBufferImpl {
    _opaque: [u8; 0],
}
pub type WGPUBuffer = *mut WGPUBufferImpl;
#[repr(C)]
pub struct WGPUCommandBufferImpl {
    _opaque: [u8; 0],
}
pub type WGPUCommandBuffer = *mut WGPUCommandBufferImpl;
#[repr(C)]
pub struct WGPUCommandEncoderImpl {
    _opaque: [u8; 0],
}
pub type WGPUCommandEncoder = *mut WGPUCommandEncoderImpl;
#[repr(C)]
pub struct WGPUComputePassEncoderImpl {
    _opaque: [u8; 0],
}
pub type WGPUComputePassEncoder = *mut WGPUComputePassEncoderImpl;
#[repr(C)]
pub struct WGPUComputePipelineImpl {
    _opaque: [u8; 0],
}
pub type WGPUComputePipeline = *mut WGPUComputePipelineImpl;
#[repr(C)]
pub struct WGPUDeviceImpl {
    _opaque: [u8; 0],
}
pub type WGPUDevice = *mut WGPUDeviceImpl;
#[repr(C)]
pub struct WGPUInstanceImpl {
    _opaque: [u8; 0],
}
pub type WGPUInstance = *mut WGPUInstanceImpl;
#[repr(C)]
pub struct WGPUPipelineLayoutImpl {
    _opaque: [u8; 0],
}
pub type WGPUPipelineLayout = *mut WGPUPipelineLayoutImpl;
#[repr(C)]
pub struct WGPUQuerySetImpl {
    _opaque: [u8; 0],
}
pub type WGPUQuerySet = *mut WGPUQuerySetImpl;
#[repr(C)]
pub struct WGPUQueueImpl {
    _opaque: [u8; 0],
}
pub type WGPUQueue = *mut WGPUQueueImpl;
#[repr(C)]
pub struct WGPURenderPassEncoderImpl {
    _opaque: [u8; 0],
}
pub type WGPURenderPassEncoder = *mut WGPURenderPassEncoderImpl;
#[repr(C)]
pub struct WGPURenderPipelineImpl {
    _opaque: [u8; 0],
}
pub type WGPURenderPipeline = *mut WGPURenderPipelineImpl;
#[repr(C)]
pub struct WGPUSamplerImpl {
    _opaque: [u8; 0],
}
pub type WGPUSampler = *mut WGPUSamplerImpl;
#[repr(C)]
pub struct WGPUShaderModuleImpl {
    _opaque: [u8; 0],
}
pub type WGPUShaderModule = *mut WGPUShaderModuleImpl;
#[repr(C)]
pub struct WGPUSurfaceImpl {
    _opaque: [u8; 0],
}
pub type WGPUSurface = *mut WGPUSurfaceImpl;
#[repr(C)]
pub struct WGPUTextureImpl {
    _opaque: [u8; 0],
}
pub type WGPUTexture = *mut WGPUTextureImpl;
#[repr(C)]
pub struct WGPUTextureViewImpl {
    _opaque: [u8; 0],
}
pub type WGPUTextureView = *mut WGPUTextureViewImpl;

// ---- basic types ------------------------------------------------------------------------------------------------------
pub type WGPUBool = u32;
pub type WGPUBufferUsage = WGPUFlags;
pub type WGPUColorWriteMask = WGPUFlags;
pub type WGPUFlags = u64;
pub type WGPUInstanceBackend = WGPUFlags;
pub type WGPUInstanceFlag = WGPUFlags;
pub type WGPUMapMode = WGPUFlags;
pub type WGPUSubmissionIndex = u64;
pub type WGPUTextureUsage = WGPUFlags;

// ---- enums: a C enum is an int; each value is the header's ---------------------------------------------------------
pub type WGPUAdapterType = u32;
pub const WGPUAdapterType_DiscreteGPU: WGPUAdapterType = 0x00000001;
pub const WGPUAdapterType_IntegratedGPU: WGPUAdapterType = 0x00000002;
pub const WGPUAdapterType_CPU: WGPUAdapterType = 0x00000003;
pub const WGPUAdapterType_Unknown: WGPUAdapterType = 0x00000004;
pub const WGPUAdapterType_Force32: WGPUAdapterType = 0x7FFFFFFF;
pub type WGPUAddressMode = u32;
pub const WGPUAddressMode_Undefined: WGPUAddressMode = 0x00000000;
pub const WGPUAddressMode_ClampToEdge: WGPUAddressMode = 0x00000001;
pub const WGPUAddressMode_Repeat: WGPUAddressMode = 0x00000002;
pub const WGPUAddressMode_MirrorRepeat: WGPUAddressMode = 0x00000003;
pub const WGPUAddressMode_Force32: WGPUAddressMode = 0x7FFFFFFF;
pub type WGPUBackendType = u32;
pub const WGPUBackendType_Undefined: WGPUBackendType = 0x00000000;
pub const WGPUBackendType_Null: WGPUBackendType = 0x00000001;
pub const WGPUBackendType_WebGPU: WGPUBackendType = 0x00000002;
pub const WGPUBackendType_D3D11: WGPUBackendType = 0x00000003;
pub const WGPUBackendType_D3D12: WGPUBackendType = 0x00000004;
pub const WGPUBackendType_Metal: WGPUBackendType = 0x00000005;
pub const WGPUBackendType_Vulkan: WGPUBackendType = 0x00000006;
pub const WGPUBackendType_OpenGL: WGPUBackendType = 0x00000007;
pub const WGPUBackendType_OpenGLES: WGPUBackendType = 0x00000008;
pub const WGPUBackendType_Force32: WGPUBackendType = 0x7FFFFFFF;
pub type WGPUBlendFactor = u32;
pub const WGPUBlendFactor_Undefined: WGPUBlendFactor = 0x00000000;
pub const WGPUBlendFactor_Zero: WGPUBlendFactor = 0x00000001;
pub const WGPUBlendFactor_One: WGPUBlendFactor = 0x00000002;
pub const WGPUBlendFactor_Src: WGPUBlendFactor = 0x00000003;
pub const WGPUBlendFactor_OneMinusSrc: WGPUBlendFactor = 0x00000004;
pub const WGPUBlendFactor_SrcAlpha: WGPUBlendFactor = 0x00000005;
pub const WGPUBlendFactor_OneMinusSrcAlpha: WGPUBlendFactor = 0x00000006;
pub const WGPUBlendFactor_Dst: WGPUBlendFactor = 0x00000007;
pub const WGPUBlendFactor_OneMinusDst: WGPUBlendFactor = 0x00000008;
pub const WGPUBlendFactor_DstAlpha: WGPUBlendFactor = 0x00000009;
pub const WGPUBlendFactor_OneMinusDstAlpha: WGPUBlendFactor = 0x0000000A;
pub const WGPUBlendFactor_SrcAlphaSaturated: WGPUBlendFactor = 0x0000000B;
pub const WGPUBlendFactor_Constant: WGPUBlendFactor = 0x0000000C;
pub const WGPUBlendFactor_OneMinusConstant: WGPUBlendFactor = 0x0000000D;
pub const WGPUBlendFactor_Src1: WGPUBlendFactor = 0x0000000E;
pub const WGPUBlendFactor_OneMinusSrc1: WGPUBlendFactor = 0x0000000F;
pub const WGPUBlendFactor_Src1Alpha: WGPUBlendFactor = 0x00000010;
pub const WGPUBlendFactor_OneMinusSrc1Alpha: WGPUBlendFactor = 0x00000011;
pub const WGPUBlendFactor_Force32: WGPUBlendFactor = 0x7FFFFFFF;
pub type WGPUBlendOperation = u32;
pub const WGPUBlendOperation_Undefined: WGPUBlendOperation = 0x00000000;
pub const WGPUBlendOperation_Add: WGPUBlendOperation = 0x00000001;
pub const WGPUBlendOperation_Subtract: WGPUBlendOperation = 0x00000002;
pub const WGPUBlendOperation_ReverseSubtract: WGPUBlendOperation = 0x00000003;
pub const WGPUBlendOperation_Min: WGPUBlendOperation = 0x00000004;
pub const WGPUBlendOperation_Max: WGPUBlendOperation = 0x00000005;
pub const WGPUBlendOperation_Force32: WGPUBlendOperation = 0x7FFFFFFF;
pub type WGPUCallbackMode = u32;
pub const WGPUCallbackMode_WaitAnyOnly: WGPUCallbackMode = 0x00000001;
pub const WGPUCallbackMode_AllowProcessEvents: WGPUCallbackMode = 0x00000002;
pub const WGPUCallbackMode_AllowSpontaneous: WGPUCallbackMode = 0x00000003;
pub const WGPUCallbackMode_Force32: WGPUCallbackMode = 0x7FFFFFFF;
pub type WGPUCompareFunction = u32;
pub const WGPUCompareFunction_Undefined: WGPUCompareFunction = 0x00000000;
pub const WGPUCompareFunction_Never: WGPUCompareFunction = 0x00000001;
pub const WGPUCompareFunction_Less: WGPUCompareFunction = 0x00000002;
pub const WGPUCompareFunction_Equal: WGPUCompareFunction = 0x00000003;
pub const WGPUCompareFunction_LessEqual: WGPUCompareFunction = 0x00000004;
pub const WGPUCompareFunction_Greater: WGPUCompareFunction = 0x00000005;
pub const WGPUCompareFunction_NotEqual: WGPUCompareFunction = 0x00000006;
pub const WGPUCompareFunction_GreaterEqual: WGPUCompareFunction = 0x00000007;
pub const WGPUCompareFunction_Always: WGPUCompareFunction = 0x00000008;
pub const WGPUCompareFunction_Force32: WGPUCompareFunction = 0x7FFFFFFF;
pub type WGPUCompositeAlphaMode = u32;
pub const WGPUCompositeAlphaMode_Auto: WGPUCompositeAlphaMode = 0x00000000;
pub const WGPUCompositeAlphaMode_Opaque: WGPUCompositeAlphaMode = 0x00000001;
pub const WGPUCompositeAlphaMode_Premultiplied: WGPUCompositeAlphaMode = 0x00000002;
pub const WGPUCompositeAlphaMode_Unpremultiplied: WGPUCompositeAlphaMode = 0x00000003;
pub const WGPUCompositeAlphaMode_Inherit: WGPUCompositeAlphaMode = 0x00000004;
pub const WGPUCompositeAlphaMode_Force32: WGPUCompositeAlphaMode = 0x7FFFFFFF;
pub type WGPUCullMode = u32;
pub const WGPUCullMode_Undefined: WGPUCullMode = 0x00000000;
pub const WGPUCullMode_None: WGPUCullMode = 0x00000001;
pub const WGPUCullMode_Front: WGPUCullMode = 0x00000002;
pub const WGPUCullMode_Back: WGPUCullMode = 0x00000003;
pub const WGPUCullMode_Force32: WGPUCullMode = 0x7FFFFFFF;
pub type WGPUDeviceLostReason = u32;
pub const WGPUDeviceLostReason_Unknown: WGPUDeviceLostReason = 0x00000001;
pub const WGPUDeviceLostReason_Destroyed: WGPUDeviceLostReason = 0x00000002;
pub const WGPUDeviceLostReason_CallbackCancelled: WGPUDeviceLostReason = 0x00000003;
pub const WGPUDeviceLostReason_FailedCreation: WGPUDeviceLostReason = 0x00000004;
pub const WGPUDeviceLostReason_Force32: WGPUDeviceLostReason = 0x7FFFFFFF;
pub type WGPUDx12Compiler = u32;
pub const WGPUDx12Compiler_Undefined: WGPUDx12Compiler = 0x00000000;
pub const WGPUDx12Compiler_Fxc: WGPUDx12Compiler = 0x00000001;
pub const WGPUDx12Compiler_Dxc: WGPUDx12Compiler = 0x00000002;
pub const WGPUDx12Compiler_Force32: WGPUDx12Compiler = 0x7FFFFFFF;
pub type WGPUDx12SwapchainKind = u32;
pub const WGPUDx12SwapchainKind_Undefined: WGPUDx12SwapchainKind = 0x00000000;
pub const WGPUDx12SwapchainKind_DxgiFromHwnd: WGPUDx12SwapchainKind = 0x00000001;
pub const WGPUDx12SwapchainKind_DxgiFromVisual: WGPUDx12SwapchainKind = 0x00000002;
pub const WGPUDx12SwapchainKind_Force32: WGPUDx12SwapchainKind = 0x7FFFFFFF;
pub type WGPUDxcMaxShaderModel = u32;
pub const WGPUDxcMaxShaderModel_V6_0: WGPUDxcMaxShaderModel = 0x00000000;
pub const WGPUDxcMaxShaderModel_V6_1: WGPUDxcMaxShaderModel = 0x00000001;
pub const WGPUDxcMaxShaderModel_V6_2: WGPUDxcMaxShaderModel = 0x00000002;
pub const WGPUDxcMaxShaderModel_V6_3: WGPUDxcMaxShaderModel = 0x00000003;
pub const WGPUDxcMaxShaderModel_V6_4: WGPUDxcMaxShaderModel = 0x00000004;
pub const WGPUDxcMaxShaderModel_V6_5: WGPUDxcMaxShaderModel = 0x00000005;
pub const WGPUDxcMaxShaderModel_V6_6: WGPUDxcMaxShaderModel = 0x00000006;
pub const WGPUDxcMaxShaderModel_V6_7: WGPUDxcMaxShaderModel = 0x00000007;
pub const WGPUDxcMaxShaderModel_Force32: WGPUDxcMaxShaderModel = 0x7FFFFFFF;
pub type WGPUErrorType = u32;
pub const WGPUErrorType_NoError: WGPUErrorType = 0x00000001;
pub const WGPUErrorType_Validation: WGPUErrorType = 0x00000002;
pub const WGPUErrorType_OutOfMemory: WGPUErrorType = 0x00000003;
pub const WGPUErrorType_Internal: WGPUErrorType = 0x00000004;
pub const WGPUErrorType_Unknown: WGPUErrorType = 0x00000005;
pub const WGPUErrorType_Force32: WGPUErrorType = 0x7FFFFFFF;
pub type WGPUFeatureName = u32;
pub const WGPUFeatureName_CoreFeaturesAndLimits: WGPUFeatureName = 0x00000001;
pub const WGPUFeatureName_DepthClipControl: WGPUFeatureName = 0x00000002;
pub const WGPUFeatureName_Depth32FloatStencil8: WGPUFeatureName = 0x00000003;
pub const WGPUFeatureName_TextureCompressionBC: WGPUFeatureName = 0x00000004;
pub const WGPUFeatureName_TextureCompressionBCSliced3D: WGPUFeatureName = 0x00000005;
pub const WGPUFeatureName_TextureCompressionETC2: WGPUFeatureName = 0x00000006;
pub const WGPUFeatureName_TextureCompressionASTC: WGPUFeatureName = 0x00000007;
pub const WGPUFeatureName_TextureCompressionASTCSliced3D: WGPUFeatureName = 0x00000008;
pub const WGPUFeatureName_TimestampQuery: WGPUFeatureName = 0x00000009;
pub const WGPUFeatureName_IndirectFirstInstance: WGPUFeatureName = 0x0000000A;
pub const WGPUFeatureName_ShaderF16: WGPUFeatureName = 0x0000000B;
pub const WGPUFeatureName_RG11B10UfloatRenderable: WGPUFeatureName = 0x0000000C;
pub const WGPUFeatureName_BGRA8UnormStorage: WGPUFeatureName = 0x0000000D;
pub const WGPUFeatureName_Float32Filterable: WGPUFeatureName = 0x0000000E;
pub const WGPUFeatureName_Float32Blendable: WGPUFeatureName = 0x0000000F;
pub const WGPUFeatureName_ClipDistances: WGPUFeatureName = 0x00000010;
pub const WGPUFeatureName_DualSourceBlending: WGPUFeatureName = 0x00000011;
pub const WGPUFeatureName_Subgroups: WGPUFeatureName = 0x00000012;
pub const WGPUFeatureName_TextureFormatsTier1: WGPUFeatureName = 0x00000013;
pub const WGPUFeatureName_TextureFormatsTier2: WGPUFeatureName = 0x00000014;
pub const WGPUFeatureName_PrimitiveIndex: WGPUFeatureName = 0x00000015;
pub const WGPUFeatureName_TextureComponentSwizzle: WGPUFeatureName = 0x00000016;
pub const WGPUFeatureName_Force32: WGPUFeatureName = 0x7FFFFFFF;
pub type WGPUFilterMode = u32;
pub const WGPUFilterMode_Undefined: WGPUFilterMode = 0x00000000;
pub const WGPUFilterMode_Nearest: WGPUFilterMode = 0x00000001;
pub const WGPUFilterMode_Linear: WGPUFilterMode = 0x00000002;
pub const WGPUFilterMode_Force32: WGPUFilterMode = 0x7FFFFFFF;
pub type WGPUFrontFace = u32;
pub const WGPUFrontFace_Undefined: WGPUFrontFace = 0x00000000;
pub const WGPUFrontFace_CCW: WGPUFrontFace = 0x00000001;
pub const WGPUFrontFace_CW: WGPUFrontFace = 0x00000002;
pub const WGPUFrontFace_Force32: WGPUFrontFace = 0x7FFFFFFF;
pub type WGPUGLFenceBehaviour = u32;
pub const WGPUGLFenceBehaviour_Normal: WGPUGLFenceBehaviour = 0x00000000;
pub const WGPUGLFenceBehaviour_AutoFinish: WGPUGLFenceBehaviour = 0x00000001;
pub const WGPUGLFenceBehaviour_Force32: WGPUGLFenceBehaviour = 0x7FFFFFFF;
pub type WGPUGles3MinorVersion = u32;
pub const WGPUGles3MinorVersion_Automatic: WGPUGles3MinorVersion = 0x00000000;
pub const WGPUGles3MinorVersion_Version0: WGPUGles3MinorVersion = 0x00000001;
pub const WGPUGles3MinorVersion_Version1: WGPUGles3MinorVersion = 0x00000002;
pub const WGPUGles3MinorVersion_Version2: WGPUGles3MinorVersion = 0x00000003;
pub const WGPUGles3MinorVersion_Force32: WGPUGles3MinorVersion = 0x7FFFFFFF;
pub type WGPUIndexFormat = u32;
pub const WGPUIndexFormat_Undefined: WGPUIndexFormat = 0x00000000;
pub const WGPUIndexFormat_Uint16: WGPUIndexFormat = 0x00000001;
pub const WGPUIndexFormat_Uint32: WGPUIndexFormat = 0x00000002;
pub const WGPUIndexFormat_Force32: WGPUIndexFormat = 0x7FFFFFFF;
pub type WGPUInstanceFeatureName = u32;
pub const WGPUInstanceFeatureName_TimedWaitAny: WGPUInstanceFeatureName = 0x00000001;
pub const WGPUInstanceFeatureName_ShaderSourceSPIRV: WGPUInstanceFeatureName = 0x00000002;
pub const WGPUInstanceFeatureName_MultipleDevicesPerAdapter: WGPUInstanceFeatureName = 0x00000003;
pub const WGPUInstanceFeatureName_Force32: WGPUInstanceFeatureName = 0x7FFFFFFF;
pub type WGPULoadOp = u32;
pub const WGPULoadOp_Undefined: WGPULoadOp = 0x00000000;
pub const WGPULoadOp_Load: WGPULoadOp = 0x00000001;
pub const WGPULoadOp_Clear: WGPULoadOp = 0x00000002;
pub const WGPULoadOp_Force32: WGPULoadOp = 0x7FFFFFFF;
pub type WGPUMapAsyncStatus = u32;
pub const WGPUMapAsyncStatus_Success: WGPUMapAsyncStatus = 0x00000001;
pub const WGPUMapAsyncStatus_CallbackCancelled: WGPUMapAsyncStatus = 0x00000002;
pub const WGPUMapAsyncStatus_Error: WGPUMapAsyncStatus = 0x00000003;
pub const WGPUMapAsyncStatus_Aborted: WGPUMapAsyncStatus = 0x00000004;
pub const WGPUMapAsyncStatus_Force32: WGPUMapAsyncStatus = 0x7FFFFFFF;
pub type WGPUMipmapFilterMode = u32;
pub const WGPUMipmapFilterMode_Undefined: WGPUMipmapFilterMode = 0x00000000;
pub const WGPUMipmapFilterMode_Nearest: WGPUMipmapFilterMode = 0x00000001;
pub const WGPUMipmapFilterMode_Linear: WGPUMipmapFilterMode = 0x00000002;
pub const WGPUMipmapFilterMode_Force32: WGPUMipmapFilterMode = 0x7FFFFFFF;
pub type WGPUNativeDisplayHandleType = u32;
pub const WGPUNativeDisplayHandleType_None: WGPUNativeDisplayHandleType = 0x00000000;
pub const WGPUNativeDisplayHandleType_Xlib: WGPUNativeDisplayHandleType = 0x00000001;
pub const WGPUNativeDisplayHandleType_Xcb: WGPUNativeDisplayHandleType = 0x00000002;
pub const WGPUNativeDisplayHandleType_Wayland: WGPUNativeDisplayHandleType = 0x00000003;
pub const WGPUNativeDisplayHandleType_Force32: WGPUNativeDisplayHandleType = 0x7FFFFFFF;
pub type WGPUNativeSType = u32;
pub const WGPUSType_DeviceExtras: WGPUNativeSType = 0x00030001;
pub const WGPUSType_NativeLimits: WGPUNativeSType = 0x00030002;
pub const WGPUSType_ShaderSourceGLSL: WGPUNativeSType = 0x00030003;
pub const WGPUSType_InstanceExtras: WGPUNativeSType = 0x00030004;
pub const WGPUSType_BindGroupEntryExtras: WGPUNativeSType = 0x00030005;
pub const WGPUSType_BindGroupLayoutEntryExtras: WGPUNativeSType = 0x00030006;
pub const WGPUSType_QuerySetDescriptorExtras: WGPUNativeSType = 0x00030007;
pub const WGPUSType_SurfaceConfigurationExtras: WGPUNativeSType = 0x00030008;
pub const WGPUSType_SurfaceSourceSwapChainPanel: WGPUNativeSType = 0x00030009;
pub const WGPUSType_PrimitiveStateExtras: WGPUNativeSType = 0x0003000A;
pub const WGPUSType_SamplerDescriptorExtras: WGPUNativeSType = 0x0003000B;
pub const WGPUNativeSType_Force32: WGPUNativeSType = 0x7FFFFFFF;
pub type WGPUOptionalBool = u32;
pub const WGPUOptionalBool_False: WGPUOptionalBool = 0x00000000;
pub const WGPUOptionalBool_True: WGPUOptionalBool = 0x00000001;
pub const WGPUOptionalBool_Undefined: WGPUOptionalBool = 0x00000002;
pub const WGPUOptionalBool_Force32: WGPUOptionalBool = 0x7FFFFFFF;
pub type WGPUPresentMode = u32;
pub const WGPUPresentMode_Undefined: WGPUPresentMode = 0x00000000;
pub const WGPUPresentMode_Fifo: WGPUPresentMode = 0x00000001;
pub const WGPUPresentMode_FifoRelaxed: WGPUPresentMode = 0x00000002;
pub const WGPUPresentMode_Immediate: WGPUPresentMode = 0x00000003;
pub const WGPUPresentMode_Mailbox: WGPUPresentMode = 0x00000004;
pub const WGPUPresentMode_Force32: WGPUPresentMode = 0x7FFFFFFF;
pub type WGPUPrimitiveTopology = u32;
pub const WGPUPrimitiveTopology_Undefined: WGPUPrimitiveTopology = 0x00000000;
pub const WGPUPrimitiveTopology_PointList: WGPUPrimitiveTopology = 0x00000001;
pub const WGPUPrimitiveTopology_LineList: WGPUPrimitiveTopology = 0x00000002;
pub const WGPUPrimitiveTopology_LineStrip: WGPUPrimitiveTopology = 0x00000003;
pub const WGPUPrimitiveTopology_TriangleList: WGPUPrimitiveTopology = 0x00000004;
pub const WGPUPrimitiveTopology_TriangleStrip: WGPUPrimitiveTopology = 0x00000005;
pub const WGPUPrimitiveTopology_Force32: WGPUPrimitiveTopology = 0x7FFFFFFF;
pub type WGPUQueryType = u32;
pub const WGPUQueryType_Occlusion: WGPUQueryType = 0x00000001;
pub const WGPUQueryType_Timestamp: WGPUQueryType = 0x00000002;
pub const WGPUQueryType_Force32: WGPUQueryType = 0x7FFFFFFF;
pub type WGPURequestDeviceStatus = u32;
pub const WGPURequestDeviceStatus_Success: WGPURequestDeviceStatus = 0x00000001;
pub const WGPURequestDeviceStatus_CallbackCancelled: WGPURequestDeviceStatus = 0x00000002;
pub const WGPURequestDeviceStatus_Error: WGPURequestDeviceStatus = 0x00000003;
pub const WGPURequestDeviceStatus_Force32: WGPURequestDeviceStatus = 0x7FFFFFFF;
pub type WGPUSType = u32;
pub const WGPUSType_ShaderSourceSPIRV: WGPUSType = 0x00000001;
pub const WGPUSType_ShaderSourceWGSL: WGPUSType = 0x00000002;
pub const WGPUSType_RenderPassMaxDrawCount: WGPUSType = 0x00000003;
pub const WGPUSType_SurfaceSourceMetalLayer: WGPUSType = 0x00000004;
pub const WGPUSType_SurfaceSourceWindowsHWND: WGPUSType = 0x00000005;
pub const WGPUSType_SurfaceSourceXlibWindow: WGPUSType = 0x00000006;
pub const WGPUSType_SurfaceSourceWaylandSurface: WGPUSType = 0x00000007;
pub const WGPUSType_SurfaceSourceAndroidNativeWindow: WGPUSType = 0x00000008;
pub const WGPUSType_SurfaceSourceXCBWindow: WGPUSType = 0x00000009;
pub const WGPUSType_SurfaceColorManagement: WGPUSType = 0x0000000A;
pub const WGPUSType_RequestAdapterWebXROptions: WGPUSType = 0x0000000B;
pub const WGPUSType_TextureComponentSwizzleDescriptor: WGPUSType = 0x0000000C;
pub const WGPUSType_ExternalTextureBindingLayout: WGPUSType = 0x0000000D;
pub const WGPUSType_ExternalTextureBindingEntry: WGPUSType = 0x0000000E;
pub const WGPUSType_CompatibilityModeLimits: WGPUSType = 0x0000000F;
pub const WGPUSType_TextureBindingViewDimension: WGPUSType = 0x00000010;
pub const WGPUSType_Force32: WGPUSType = 0x7FFFFFFF;
pub type WGPUStatus = u32;
pub const WGPUStatus_Success: WGPUStatus = 0x00000001;
pub const WGPUStatus_Error: WGPUStatus = 0x00000002;
pub const WGPUStatus_Force32: WGPUStatus = 0x7FFFFFFF;
pub type WGPUStencilOperation = u32;
pub const WGPUStencilOperation_Undefined: WGPUStencilOperation = 0x00000000;
pub const WGPUStencilOperation_Keep: WGPUStencilOperation = 0x00000001;
pub const WGPUStencilOperation_Zero: WGPUStencilOperation = 0x00000002;
pub const WGPUStencilOperation_Replace: WGPUStencilOperation = 0x00000003;
pub const WGPUStencilOperation_Invert: WGPUStencilOperation = 0x00000004;
pub const WGPUStencilOperation_IncrementClamp: WGPUStencilOperation = 0x00000005;
pub const WGPUStencilOperation_DecrementClamp: WGPUStencilOperation = 0x00000006;
pub const WGPUStencilOperation_IncrementWrap: WGPUStencilOperation = 0x00000007;
pub const WGPUStencilOperation_DecrementWrap: WGPUStencilOperation = 0x00000008;
pub const WGPUStencilOperation_Force32: WGPUStencilOperation = 0x7FFFFFFF;
pub type WGPUStoreOp = u32;
pub const WGPUStoreOp_Undefined: WGPUStoreOp = 0x00000000;
pub const WGPUStoreOp_Store: WGPUStoreOp = 0x00000001;
pub const WGPUStoreOp_Discard: WGPUStoreOp = 0x00000002;
pub const WGPUStoreOp_Force32: WGPUStoreOp = 0x7FFFFFFF;
pub type WGPUSurfaceGetCurrentTextureStatus = u32;
pub const WGPUSurfaceGetCurrentTextureStatus_SuccessOptimal: WGPUSurfaceGetCurrentTextureStatus = 0x00000001;
pub const WGPUSurfaceGetCurrentTextureStatus_SuccessSuboptimal: WGPUSurfaceGetCurrentTextureStatus = 0x00000002;
pub const WGPUSurfaceGetCurrentTextureStatus_Timeout: WGPUSurfaceGetCurrentTextureStatus = 0x00000003;
pub const WGPUSurfaceGetCurrentTextureStatus_Outdated: WGPUSurfaceGetCurrentTextureStatus = 0x00000004;
pub const WGPUSurfaceGetCurrentTextureStatus_Lost: WGPUSurfaceGetCurrentTextureStatus = 0x00000005;
pub const WGPUSurfaceGetCurrentTextureStatus_Error: WGPUSurfaceGetCurrentTextureStatus = 0x00000006;
pub const WGPUSurfaceGetCurrentTextureStatus_Force32: WGPUSurfaceGetCurrentTextureStatus = 0x7FFFFFFF;
pub type WGPUTextureAspect = u32;
pub const WGPUTextureAspect_Undefined: WGPUTextureAspect = 0x00000000;
pub const WGPUTextureAspect_All: WGPUTextureAspect = 0x00000001;
pub const WGPUTextureAspect_StencilOnly: WGPUTextureAspect = 0x00000002;
pub const WGPUTextureAspect_DepthOnly: WGPUTextureAspect = 0x00000003;
pub const WGPUTextureAspect_Force32: WGPUTextureAspect = 0x7FFFFFFF;
pub type WGPUTextureDimension = u32;
pub const WGPUTextureDimension_Undefined: WGPUTextureDimension = 0x00000000;
pub const WGPUTextureDimension_1D: WGPUTextureDimension = 0x00000001;
pub const WGPUTextureDimension_2D: WGPUTextureDimension = 0x00000002;
pub const WGPUTextureDimension_3D: WGPUTextureDimension = 0x00000003;
pub const WGPUTextureDimension_Force32: WGPUTextureDimension = 0x7FFFFFFF;
pub type WGPUTextureFormat = u32;
pub const WGPUTextureFormat_Undefined: WGPUTextureFormat = 0x00000000;
pub const WGPUTextureFormat_R8Unorm: WGPUTextureFormat = 0x00000001;
pub const WGPUTextureFormat_R8Snorm: WGPUTextureFormat = 0x00000002;
pub const WGPUTextureFormat_R8Uint: WGPUTextureFormat = 0x00000003;
pub const WGPUTextureFormat_R8Sint: WGPUTextureFormat = 0x00000004;
pub const WGPUTextureFormat_R16Unorm: WGPUTextureFormat = 0x00000005;
pub const WGPUTextureFormat_R16Snorm: WGPUTextureFormat = 0x00000006;
pub const WGPUTextureFormat_R16Uint: WGPUTextureFormat = 0x00000007;
pub const WGPUTextureFormat_R16Sint: WGPUTextureFormat = 0x00000008;
pub const WGPUTextureFormat_R16Float: WGPUTextureFormat = 0x00000009;
pub const WGPUTextureFormat_RG8Unorm: WGPUTextureFormat = 0x0000000A;
pub const WGPUTextureFormat_RG8Snorm: WGPUTextureFormat = 0x0000000B;
pub const WGPUTextureFormat_RG8Uint: WGPUTextureFormat = 0x0000000C;
pub const WGPUTextureFormat_RG8Sint: WGPUTextureFormat = 0x0000000D;
pub const WGPUTextureFormat_R32Float: WGPUTextureFormat = 0x0000000E;
pub const WGPUTextureFormat_R32Uint: WGPUTextureFormat = 0x0000000F;
pub const WGPUTextureFormat_R32Sint: WGPUTextureFormat = 0x00000010;
pub const WGPUTextureFormat_RG16Unorm: WGPUTextureFormat = 0x00000011;
pub const WGPUTextureFormat_RG16Snorm: WGPUTextureFormat = 0x00000012;
pub const WGPUTextureFormat_RG16Uint: WGPUTextureFormat = 0x00000013;
pub const WGPUTextureFormat_RG16Sint: WGPUTextureFormat = 0x00000014;
pub const WGPUTextureFormat_RG16Float: WGPUTextureFormat = 0x00000015;
pub const WGPUTextureFormat_RGBA8Unorm: WGPUTextureFormat = 0x00000016;
pub const WGPUTextureFormat_RGBA8UnormSrgb: WGPUTextureFormat = 0x00000017;
pub const WGPUTextureFormat_RGBA8Snorm: WGPUTextureFormat = 0x00000018;
pub const WGPUTextureFormat_RGBA8Uint: WGPUTextureFormat = 0x00000019;
pub const WGPUTextureFormat_RGBA8Sint: WGPUTextureFormat = 0x0000001A;
pub const WGPUTextureFormat_BGRA8Unorm: WGPUTextureFormat = 0x0000001B;
pub const WGPUTextureFormat_BGRA8UnormSrgb: WGPUTextureFormat = 0x0000001C;
pub const WGPUTextureFormat_RGB10A2Uint: WGPUTextureFormat = 0x0000001D;
pub const WGPUTextureFormat_RGB10A2Unorm: WGPUTextureFormat = 0x0000001E;
pub const WGPUTextureFormat_RG11B10Ufloat: WGPUTextureFormat = 0x0000001F;
pub const WGPUTextureFormat_RGB9E5Ufloat: WGPUTextureFormat = 0x00000020;
pub const WGPUTextureFormat_RG32Float: WGPUTextureFormat = 0x00000021;
pub const WGPUTextureFormat_RG32Uint: WGPUTextureFormat = 0x00000022;
pub const WGPUTextureFormat_RG32Sint: WGPUTextureFormat = 0x00000023;
pub const WGPUTextureFormat_RGBA16Unorm: WGPUTextureFormat = 0x00000024;
pub const WGPUTextureFormat_RGBA16Snorm: WGPUTextureFormat = 0x00000025;
pub const WGPUTextureFormat_RGBA16Uint: WGPUTextureFormat = 0x00000026;
pub const WGPUTextureFormat_RGBA16Sint: WGPUTextureFormat = 0x00000027;
pub const WGPUTextureFormat_RGBA16Float: WGPUTextureFormat = 0x00000028;
pub const WGPUTextureFormat_RGBA32Float: WGPUTextureFormat = 0x00000029;
pub const WGPUTextureFormat_RGBA32Uint: WGPUTextureFormat = 0x0000002A;
pub const WGPUTextureFormat_RGBA32Sint: WGPUTextureFormat = 0x0000002B;
pub const WGPUTextureFormat_Stencil8: WGPUTextureFormat = 0x0000002C;
pub const WGPUTextureFormat_Depth16Unorm: WGPUTextureFormat = 0x0000002D;
pub const WGPUTextureFormat_Depth24Plus: WGPUTextureFormat = 0x0000002E;
pub const WGPUTextureFormat_Depth24PlusStencil8: WGPUTextureFormat = 0x0000002F;
pub const WGPUTextureFormat_Depth32Float: WGPUTextureFormat = 0x00000030;
pub const WGPUTextureFormat_Depth32FloatStencil8: WGPUTextureFormat = 0x00000031;
pub const WGPUTextureFormat_BC1RGBAUnorm: WGPUTextureFormat = 0x00000032;
pub const WGPUTextureFormat_BC1RGBAUnormSrgb: WGPUTextureFormat = 0x00000033;
pub const WGPUTextureFormat_BC2RGBAUnorm: WGPUTextureFormat = 0x00000034;
pub const WGPUTextureFormat_BC2RGBAUnormSrgb: WGPUTextureFormat = 0x00000035;
pub const WGPUTextureFormat_BC3RGBAUnorm: WGPUTextureFormat = 0x00000036;
pub const WGPUTextureFormat_BC3RGBAUnormSrgb: WGPUTextureFormat = 0x00000037;
pub const WGPUTextureFormat_BC4RUnorm: WGPUTextureFormat = 0x00000038;
pub const WGPUTextureFormat_BC4RSnorm: WGPUTextureFormat = 0x00000039;
pub const WGPUTextureFormat_BC5RGUnorm: WGPUTextureFormat = 0x0000003A;
pub const WGPUTextureFormat_BC5RGSnorm: WGPUTextureFormat = 0x0000003B;
pub const WGPUTextureFormat_BC6HRGBUfloat: WGPUTextureFormat = 0x0000003C;
pub const WGPUTextureFormat_BC6HRGBFloat: WGPUTextureFormat = 0x0000003D;
pub const WGPUTextureFormat_BC7RGBAUnorm: WGPUTextureFormat = 0x0000003E;
pub const WGPUTextureFormat_BC7RGBAUnormSrgb: WGPUTextureFormat = 0x0000003F;
pub const WGPUTextureFormat_ETC2RGB8Unorm: WGPUTextureFormat = 0x00000040;
pub const WGPUTextureFormat_ETC2RGB8UnormSrgb: WGPUTextureFormat = 0x00000041;
pub const WGPUTextureFormat_ETC2RGB8A1Unorm: WGPUTextureFormat = 0x00000042;
pub const WGPUTextureFormat_ETC2RGB8A1UnormSrgb: WGPUTextureFormat = 0x00000043;
pub const WGPUTextureFormat_ETC2RGBA8Unorm: WGPUTextureFormat = 0x00000044;
pub const WGPUTextureFormat_ETC2RGBA8UnormSrgb: WGPUTextureFormat = 0x00000045;
pub const WGPUTextureFormat_EACR11Unorm: WGPUTextureFormat = 0x00000046;
pub const WGPUTextureFormat_EACR11Snorm: WGPUTextureFormat = 0x00000047;
pub const WGPUTextureFormat_EACRG11Unorm: WGPUTextureFormat = 0x00000048;
pub const WGPUTextureFormat_EACRG11Snorm: WGPUTextureFormat = 0x00000049;
pub const WGPUTextureFormat_ASTC4x4Unorm: WGPUTextureFormat = 0x0000004A;
pub const WGPUTextureFormat_ASTC4x4UnormSrgb: WGPUTextureFormat = 0x0000004B;
pub const WGPUTextureFormat_ASTC5x4Unorm: WGPUTextureFormat = 0x0000004C;
pub const WGPUTextureFormat_ASTC5x4UnormSrgb: WGPUTextureFormat = 0x0000004D;
pub const WGPUTextureFormat_ASTC5x5Unorm: WGPUTextureFormat = 0x0000004E;
pub const WGPUTextureFormat_ASTC5x5UnormSrgb: WGPUTextureFormat = 0x0000004F;
pub const WGPUTextureFormat_ASTC6x5Unorm: WGPUTextureFormat = 0x00000050;
pub const WGPUTextureFormat_ASTC6x5UnormSrgb: WGPUTextureFormat = 0x00000051;
pub const WGPUTextureFormat_ASTC6x6Unorm: WGPUTextureFormat = 0x00000052;
pub const WGPUTextureFormat_ASTC6x6UnormSrgb: WGPUTextureFormat = 0x00000053;
pub const WGPUTextureFormat_ASTC8x5Unorm: WGPUTextureFormat = 0x00000054;
pub const WGPUTextureFormat_ASTC8x5UnormSrgb: WGPUTextureFormat = 0x00000055;
pub const WGPUTextureFormat_ASTC8x6Unorm: WGPUTextureFormat = 0x00000056;
pub const WGPUTextureFormat_ASTC8x6UnormSrgb: WGPUTextureFormat = 0x00000057;
pub const WGPUTextureFormat_ASTC8x8Unorm: WGPUTextureFormat = 0x00000058;
pub const WGPUTextureFormat_ASTC8x8UnormSrgb: WGPUTextureFormat = 0x00000059;
pub const WGPUTextureFormat_ASTC10x5Unorm: WGPUTextureFormat = 0x0000005A;
pub const WGPUTextureFormat_ASTC10x5UnormSrgb: WGPUTextureFormat = 0x0000005B;
pub const WGPUTextureFormat_ASTC10x6Unorm: WGPUTextureFormat = 0x0000005C;
pub const WGPUTextureFormat_ASTC10x6UnormSrgb: WGPUTextureFormat = 0x0000005D;
pub const WGPUTextureFormat_ASTC10x8Unorm: WGPUTextureFormat = 0x0000005E;
pub const WGPUTextureFormat_ASTC10x8UnormSrgb: WGPUTextureFormat = 0x0000005F;
pub const WGPUTextureFormat_ASTC10x10Unorm: WGPUTextureFormat = 0x00000060;
pub const WGPUTextureFormat_ASTC10x10UnormSrgb: WGPUTextureFormat = 0x00000061;
pub const WGPUTextureFormat_ASTC12x10Unorm: WGPUTextureFormat = 0x00000062;
pub const WGPUTextureFormat_ASTC12x10UnormSrgb: WGPUTextureFormat = 0x00000063;
pub const WGPUTextureFormat_ASTC12x12Unorm: WGPUTextureFormat = 0x00000064;
pub const WGPUTextureFormat_ASTC12x12UnormSrgb: WGPUTextureFormat = 0x00000065;
pub const WGPUTextureFormat_Force32: WGPUTextureFormat = 0x7FFFFFFF;
pub type WGPUTextureViewDimension = u32;
pub const WGPUTextureViewDimension_Undefined: WGPUTextureViewDimension = 0x00000000;
pub const WGPUTextureViewDimension_1D: WGPUTextureViewDimension = 0x00000001;
pub const WGPUTextureViewDimension_2D: WGPUTextureViewDimension = 0x00000002;
pub const WGPUTextureViewDimension_2DArray: WGPUTextureViewDimension = 0x00000003;
pub const WGPUTextureViewDimension_Cube: WGPUTextureViewDimension = 0x00000004;
pub const WGPUTextureViewDimension_CubeArray: WGPUTextureViewDimension = 0x00000005;
pub const WGPUTextureViewDimension_3D: WGPUTextureViewDimension = 0x00000006;
pub const WGPUTextureViewDimension_Force32: WGPUTextureViewDimension = 0x7FFFFFFF;
pub type WGPUVertexFormat = u32;
pub const WGPUVertexFormat_Uint8: WGPUVertexFormat = 0x00000001;
pub const WGPUVertexFormat_Uint8x2: WGPUVertexFormat = 0x00000002;
pub const WGPUVertexFormat_Uint8x4: WGPUVertexFormat = 0x00000003;
pub const WGPUVertexFormat_Sint8: WGPUVertexFormat = 0x00000004;
pub const WGPUVertexFormat_Sint8x2: WGPUVertexFormat = 0x00000005;
pub const WGPUVertexFormat_Sint8x4: WGPUVertexFormat = 0x00000006;
pub const WGPUVertexFormat_Unorm8: WGPUVertexFormat = 0x00000007;
pub const WGPUVertexFormat_Unorm8x2: WGPUVertexFormat = 0x00000008;
pub const WGPUVertexFormat_Unorm8x4: WGPUVertexFormat = 0x00000009;
pub const WGPUVertexFormat_Snorm8: WGPUVertexFormat = 0x0000000A;
pub const WGPUVertexFormat_Snorm8x2: WGPUVertexFormat = 0x0000000B;
pub const WGPUVertexFormat_Snorm8x4: WGPUVertexFormat = 0x0000000C;
pub const WGPUVertexFormat_Uint16: WGPUVertexFormat = 0x0000000D;
pub const WGPUVertexFormat_Uint16x2: WGPUVertexFormat = 0x0000000E;
pub const WGPUVertexFormat_Uint16x4: WGPUVertexFormat = 0x0000000F;
pub const WGPUVertexFormat_Sint16: WGPUVertexFormat = 0x00000010;
pub const WGPUVertexFormat_Sint16x2: WGPUVertexFormat = 0x00000011;
pub const WGPUVertexFormat_Sint16x4: WGPUVertexFormat = 0x00000012;
pub const WGPUVertexFormat_Unorm16: WGPUVertexFormat = 0x00000013;
pub const WGPUVertexFormat_Unorm16x2: WGPUVertexFormat = 0x00000014;
pub const WGPUVertexFormat_Unorm16x4: WGPUVertexFormat = 0x00000015;
pub const WGPUVertexFormat_Snorm16: WGPUVertexFormat = 0x00000016;
pub const WGPUVertexFormat_Snorm16x2: WGPUVertexFormat = 0x00000017;
pub const WGPUVertexFormat_Snorm16x4: WGPUVertexFormat = 0x00000018;
pub const WGPUVertexFormat_Float16: WGPUVertexFormat = 0x00000019;
pub const WGPUVertexFormat_Float16x2: WGPUVertexFormat = 0x0000001A;
pub const WGPUVertexFormat_Float16x4: WGPUVertexFormat = 0x0000001B;
pub const WGPUVertexFormat_Float32: WGPUVertexFormat = 0x0000001C;
pub const WGPUVertexFormat_Float32x2: WGPUVertexFormat = 0x0000001D;
pub const WGPUVertexFormat_Float32x3: WGPUVertexFormat = 0x0000001E;
pub const WGPUVertexFormat_Float32x4: WGPUVertexFormat = 0x0000001F;
pub const WGPUVertexFormat_Uint32: WGPUVertexFormat = 0x00000020;
pub const WGPUVertexFormat_Uint32x2: WGPUVertexFormat = 0x00000021;
pub const WGPUVertexFormat_Uint32x3: WGPUVertexFormat = 0x00000022;
pub const WGPUVertexFormat_Uint32x4: WGPUVertexFormat = 0x00000023;
pub const WGPUVertexFormat_Sint32: WGPUVertexFormat = 0x00000024;
pub const WGPUVertexFormat_Sint32x2: WGPUVertexFormat = 0x00000025;
pub const WGPUVertexFormat_Sint32x3: WGPUVertexFormat = 0x00000026;
pub const WGPUVertexFormat_Sint32x4: WGPUVertexFormat = 0x00000027;
pub const WGPUVertexFormat_Unorm10_10_10_2: WGPUVertexFormat = 0x00000028;
pub const WGPUVertexFormat_Unorm8x4BGRA: WGPUVertexFormat = 0x00000029;
pub const WGPUVertexFormat_Force32: WGPUVertexFormat = 0x7FFFFFFF;
pub type WGPUVertexStepMode = u32;
pub const WGPUVertexStepMode_Undefined: WGPUVertexStepMode = 0x00000000;
pub const WGPUVertexStepMode_Vertex: WGPUVertexStepMode = 0x00000001;
pub const WGPUVertexStepMode_Instance: WGPUVertexStepMode = 0x00000002;
pub const WGPUVertexStepMode_Force32: WGPUVertexStepMode = 0x7FFFFFFF;

// ---- flags: WGPUFlags (u64), each value the header's ------------------------------------------------------------------
pub const WGPUBufferUsage_None: WGPUBufferUsage = 0x0000000000000000;
pub const WGPUBufferUsage_MapRead: WGPUBufferUsage = 0x0000000000000001;
pub const WGPUBufferUsage_MapWrite: WGPUBufferUsage = 0x0000000000000002;
pub const WGPUBufferUsage_CopySrc: WGPUBufferUsage = 0x0000000000000004;
pub const WGPUBufferUsage_CopyDst: WGPUBufferUsage = 0x0000000000000008;
pub const WGPUBufferUsage_Index: WGPUBufferUsage = 0x0000000000000010;
pub const WGPUBufferUsage_Vertex: WGPUBufferUsage = 0x0000000000000020;
pub const WGPUBufferUsage_Uniform: WGPUBufferUsage = 0x0000000000000040;
pub const WGPUBufferUsage_Storage: WGPUBufferUsage = 0x0000000000000080;
pub const WGPUBufferUsage_Indirect: WGPUBufferUsage = 0x0000000000000100;
pub const WGPUBufferUsage_QueryResolve: WGPUBufferUsage = 0x0000000000000200;
pub const WGPUColorWriteMask_None: WGPUColorWriteMask = 0x0000000000000000;
pub const WGPUColorWriteMask_Red: WGPUColorWriteMask = 0x0000000000000001;
pub const WGPUColorWriteMask_Green: WGPUColorWriteMask = 0x0000000000000002;
pub const WGPUColorWriteMask_Blue: WGPUColorWriteMask = 0x0000000000000004;
pub const WGPUColorWriteMask_Alpha: WGPUColorWriteMask = 0x0000000000000008;
pub const WGPUColorWriteMask_All: WGPUColorWriteMask = 0x000000000000000F;
pub const WGPUInstanceBackend_All: WGPUInstanceBackend = 0x00000000;
pub const WGPUInstanceBackend_Vulkan: WGPUInstanceBackend = 1 << 0;
pub const WGPUInstanceBackend_GL: WGPUInstanceBackend = 1 << 1;
pub const WGPUInstanceBackend_Metal: WGPUInstanceBackend = 1 << 2;
pub const WGPUInstanceBackend_DX12: WGPUInstanceBackend = 1 << 3;
pub const WGPUInstanceBackend_BrowserWebGPU: WGPUInstanceBackend = 1 << 5;
pub const WGPUInstanceBackend_Primary: WGPUInstanceBackend = (1 << 0) | (1 << 2) | (1 << 3) | (1 << 5);
pub const WGPUInstanceBackend_Secondary: WGPUInstanceBackend = 1 << 1;
pub const WGPUInstanceBackend_Force32: WGPUInstanceBackend = 0x7FFFFFFF;
pub const WGPUInstanceFlag_Empty: WGPUInstanceFlag = 0x00000000;
pub const WGPUInstanceFlag_Debug: WGPUInstanceFlag = 1 << 0;
pub const WGPUInstanceFlag_Validation: WGPUInstanceFlag = 1 << 1;
pub const WGPUInstanceFlag_DiscardHalLabels: WGPUInstanceFlag = 1 << 2;
pub const WGPUInstanceFlag_AllowUnderlyingNoncompliantAdapter: WGPUInstanceFlag = 1 << 3;
pub const WGPUInstanceFlag_GPUBasedValidation: WGPUInstanceFlag = 1 << 4;
pub const WGPUInstanceFlag_ValidationIndirectCall: WGPUInstanceFlag = 1 << 5;
pub const WGPUInstanceFlag_AutomaticTimestampNormalization: WGPUInstanceFlag = 1 << 6;
pub const WGPUInstanceFlag_Default: WGPUInstanceFlag = 1 << 24;
pub const WGPUInstanceFlag_Debugging: WGPUInstanceFlag = 1 << 25;
pub const WGPUInstanceFlag_AdvancedDebugging: WGPUInstanceFlag = 1 << 26;
pub const WGPUInstanceFlag_WithEnv: WGPUInstanceFlag = 1 << 27;
pub const WGPUInstanceFlag_Force32: WGPUInstanceFlag = 0x7FFFFFFF;
pub const WGPUMapMode_None: WGPUMapMode = 0x0000000000000000;
pub const WGPUMapMode_Read: WGPUMapMode = 0x0000000000000001;
pub const WGPUMapMode_Write: WGPUMapMode = 0x0000000000000002;
pub const WGPUTextureUsage_None: WGPUTextureUsage = 0x0000000000000000;
pub const WGPUTextureUsage_CopySrc: WGPUTextureUsage = 0x0000000000000001;
pub const WGPUTextureUsage_CopyDst: WGPUTextureUsage = 0x0000000000000002;
pub const WGPUTextureUsage_TextureBinding: WGPUTextureUsage = 0x0000000000000004;
pub const WGPUTextureUsage_StorageBinding: WGPUTextureUsage = 0x0000000000000008;
pub const WGPUTextureUsage_RenderAttachment: WGPUTextureUsage = 0x0000000000000010;
pub const WGPUTextureUsage_TransientAttachment: WGPUTextureUsage = 0x0000000000000020;

// ---- the header's numeric macros the group uses -----------------------------------------------------------------------
pub const WGPU_STRLEN: usize = usize::MAX;
pub const WGPU_QUERY_SET_INDEX_UNDEFINED: u32 = u32::MAX;
pub const WGPU_DEPTH_SLICE_UNDEFINED: u32 = u32::MAX;
pub const WGPU_WHOLE_SIZE: u64 = u64::MAX;
pub const WGPU_WHOLE_MAP_SIZE: usize = usize::MAX;
pub const WGPU_MIP_LEVEL_COUNT_UNDEFINED: u32 = u32::MAX;
pub const WGPU_ARRAY_LAYER_COUNT_UNDEFINED: u32 = u32::MAX;
pub const WGPU_COPY_STRIDE_UNDEFINED: u32 = u32::MAX;
pub const WGPU_LIMIT_U32_UNDEFINED: u32 = u32::MAX;
pub const WGPU_LIMIT_U64_UNDEFINED: u64 = u64::MAX;

// ---- callbacks: a null function pointer is None ---------------------------------------------------------------------
pub type WGPUBufferMapCallback = Option<unsafe extern "C" fn(status: WGPUMapAsyncStatus, message: WGPUStringView, userdata1: *mut c_void, userdata2: *mut c_void)>;
pub type WGPUDeviceLostCallback = Option<unsafe extern "C" fn(device: *const WGPUDevice, reason: WGPUDeviceLostReason, message: WGPUStringView, userdata1: *mut c_void, userdata2: *mut c_void)>;
pub type WGPURequestDeviceCallback = Option<unsafe extern "C" fn(status: WGPURequestDeviceStatus, device: WGPUDevice, message: WGPUStringView, userdata1: *mut c_void, userdata2: *mut c_void)>;
pub type WGPUUncapturedErrorCallback = Option<unsafe extern "C" fn(device: *const WGPUDevice, r#type: WGPUErrorType, message: WGPUStringView, userdata1: *mut c_void, userdata2: *mut c_void)>;

// ---- structs -------------------------------------------------------------------------------------------------------------
#[repr(C)]
#[derive(Clone, Copy)]
pub struct WGPUAdapterInfo {
    pub nextInChain: *mut WGPUChainedStruct,
    pub vendor: WGPUStringView,
    pub architecture: WGPUStringView,
    pub device: WGPUStringView,
    pub description: WGPUStringView,
    pub backendType: WGPUBackendType,
    pub adapterType: WGPUAdapterType,
    pub vendorID: u32,
    pub deviceID: u32,
    pub subgroupMinSize: u32,
    pub subgroupMaxSize: u32,
}
impl Default for WGPUAdapterInfo {
    fn default() -> Self {
        // SAFETY: every field is an integer, a float, a raw pointer, an Option of a function pointer or such a
        // struct, for each of which all-zero bytes are a valid value (the Zig's std.mem.zeroes)
        unsafe { std::mem::zeroed() }
    }
}
#[repr(C)]
#[derive(Clone, Copy)]
pub struct WGPUBindGroupDescriptor {
    pub nextInChain: *mut WGPUChainedStruct,
    pub label: WGPUStringView,
    pub layout: WGPUBindGroupLayout,
    pub entryCount: usize,
    pub entries: *const WGPUBindGroupEntry,
}
impl Default for WGPUBindGroupDescriptor {
    fn default() -> Self {
        // SAFETY: every field is an integer, a float, a raw pointer, an Option of a function pointer or such a
        // struct, for each of which all-zero bytes are a valid value (the Zig's std.mem.zeroes)
        unsafe { std::mem::zeroed() }
    }
}
#[repr(C)]
#[derive(Clone, Copy)]
pub struct WGPUBindGroupEntry {
    pub nextInChain: *mut WGPUChainedStruct,
    pub binding: u32,
    pub buffer: WGPUBuffer,
    pub offset: u64,
    pub size: u64,
    pub sampler: WGPUSampler,
    pub textureView: WGPUTextureView,
}
impl Default for WGPUBindGroupEntry {
    fn default() -> Self {
        // SAFETY: every field is an integer, a float, a raw pointer, an Option of a function pointer or such a
        // struct, for each of which all-zero bytes are a valid value (the Zig's std.mem.zeroes)
        unsafe { std::mem::zeroed() }
    }
}
#[repr(C)]
#[derive(Clone, Copy)]
pub struct WGPUBlendComponent {
    pub operation: WGPUBlendOperation,
    pub srcFactor: WGPUBlendFactor,
    pub dstFactor: WGPUBlendFactor,
}
impl Default for WGPUBlendComponent {
    fn default() -> Self {
        // SAFETY: every field is an integer, a float, a raw pointer, an Option of a function pointer or such a
        // struct, for each of which all-zero bytes are a valid value (the Zig's std.mem.zeroes)
        unsafe { std::mem::zeroed() }
    }
}
#[repr(C)]
#[derive(Clone, Copy)]
pub struct WGPUBlendState {
    pub color: WGPUBlendComponent,
    pub alpha: WGPUBlendComponent,
}
impl Default for WGPUBlendState {
    fn default() -> Self {
        // SAFETY: every field is an integer, a float, a raw pointer, an Option of a function pointer or such a
        // struct, for each of which all-zero bytes are a valid value (the Zig's std.mem.zeroes)
        unsafe { std::mem::zeroed() }
    }
}
#[repr(C)]
#[derive(Clone, Copy)]
pub struct WGPUBufferDescriptor {
    pub nextInChain: *mut WGPUChainedStruct,
    pub label: WGPUStringView,
    pub usage: WGPUBufferUsage,
    pub size: u64,
    pub mappedAtCreation: WGPUBool,
}
impl Default for WGPUBufferDescriptor {
    fn default() -> Self {
        // SAFETY: every field is an integer, a float, a raw pointer, an Option of a function pointer or such a
        // struct, for each of which all-zero bytes are a valid value (the Zig's std.mem.zeroes)
        unsafe { std::mem::zeroed() }
    }
}
#[repr(C)]
#[derive(Clone, Copy)]
pub struct WGPUBufferMapCallbackInfo {
    pub nextInChain: *mut WGPUChainedStruct,
    pub mode: WGPUCallbackMode,
    pub callback: WGPUBufferMapCallback,
    pub userdata1: *mut c_void,
    pub userdata2: *mut c_void,
}
impl Default for WGPUBufferMapCallbackInfo {
    fn default() -> Self {
        // SAFETY: every field is an integer, a float, a raw pointer, an Option of a function pointer or such a
        // struct, for each of which all-zero bytes are a valid value (the Zig's std.mem.zeroes)
        unsafe { std::mem::zeroed() }
    }
}
#[repr(C)]
#[derive(Clone, Copy)]
pub struct WGPUChainedStruct {
    pub next: *mut WGPUChainedStruct,
    pub sType: WGPUSType,
}
impl Default for WGPUChainedStruct {
    fn default() -> Self {
        // SAFETY: every field is an integer, a float, a raw pointer, an Option of a function pointer or such a
        // struct, for each of which all-zero bytes are a valid value (the Zig's std.mem.zeroes)
        unsafe { std::mem::zeroed() }
    }
}
#[repr(C)]
#[derive(Clone, Copy)]
pub struct WGPUColor {
    pub r: f64,
    pub g: f64,
    pub b: f64,
    pub a: f64,
}
impl Default for WGPUColor {
    fn default() -> Self {
        // SAFETY: every field is an integer, a float, a raw pointer, an Option of a function pointer or such a
        // struct, for each of which all-zero bytes are a valid value (the Zig's std.mem.zeroes)
        unsafe { std::mem::zeroed() }
    }
}
#[repr(C)]
#[derive(Clone, Copy)]
pub struct WGPUColorTargetState {
    pub nextInChain: *mut WGPUChainedStruct,
    pub format: WGPUTextureFormat,
    pub blend: *const WGPUBlendState,
    pub writeMask: WGPUColorWriteMask,
}
impl Default for WGPUColorTargetState {
    fn default() -> Self {
        // SAFETY: every field is an integer, a float, a raw pointer, an Option of a function pointer or such a
        // struct, for each of which all-zero bytes are a valid value (the Zig's std.mem.zeroes)
        unsafe { std::mem::zeroed() }
    }
}
#[repr(C)]
#[derive(Clone, Copy)]
pub struct WGPUCommandBufferDescriptor {
    pub nextInChain: *mut WGPUChainedStruct,
    pub label: WGPUStringView,
}
impl Default for WGPUCommandBufferDescriptor {
    fn default() -> Self {
        // SAFETY: every field is an integer, a float, a raw pointer, an Option of a function pointer or such a
        // struct, for each of which all-zero bytes are a valid value (the Zig's std.mem.zeroes)
        unsafe { std::mem::zeroed() }
    }
}
#[repr(C)]
#[derive(Clone, Copy)]
pub struct WGPUCommandEncoderDescriptor {
    pub nextInChain: *mut WGPUChainedStruct,
    pub label: WGPUStringView,
}
impl Default for WGPUCommandEncoderDescriptor {
    fn default() -> Self {
        // SAFETY: every field is an integer, a float, a raw pointer, an Option of a function pointer or such a
        // struct, for each of which all-zero bytes are a valid value (the Zig's std.mem.zeroes)
        unsafe { std::mem::zeroed() }
    }
}
#[repr(C)]
#[derive(Clone, Copy)]
pub struct WGPUComputePassDescriptor {
    pub nextInChain: *mut WGPUChainedStruct,
    pub label: WGPUStringView,
    pub timestampWrites: *const WGPUPassTimestampWrites,
}
impl Default for WGPUComputePassDescriptor {
    fn default() -> Self {
        // SAFETY: every field is an integer, a float, a raw pointer, an Option of a function pointer or such a
        // struct, for each of which all-zero bytes are a valid value (the Zig's std.mem.zeroes)
        unsafe { std::mem::zeroed() }
    }
}
#[repr(C)]
#[derive(Clone, Copy)]
pub struct WGPUComputePipelineDescriptor {
    pub nextInChain: *mut WGPUChainedStruct,
    pub label: WGPUStringView,
    pub layout: WGPUPipelineLayout,
    pub compute: WGPUComputeState,
}
impl Default for WGPUComputePipelineDescriptor {
    fn default() -> Self {
        // SAFETY: every field is an integer, a float, a raw pointer, an Option of a function pointer or such a
        // struct, for each of which all-zero bytes are a valid value (the Zig's std.mem.zeroes)
        unsafe { std::mem::zeroed() }
    }
}
#[repr(C)]
#[derive(Clone, Copy)]
pub struct WGPUComputeState {
    pub nextInChain: *mut WGPUChainedStruct,
    pub module: WGPUShaderModule,
    pub entryPoint: WGPUStringView,
    pub constantCount: usize,
    pub constants: *const WGPUConstantEntry,
}
impl Default for WGPUComputeState {
    fn default() -> Self {
        // SAFETY: every field is an integer, a float, a raw pointer, an Option of a function pointer or such a
        // struct, for each of which all-zero bytes are a valid value (the Zig's std.mem.zeroes)
        unsafe { std::mem::zeroed() }
    }
}
#[repr(C)]
#[derive(Clone, Copy)]
pub struct WGPUConstantEntry {
    pub nextInChain: *mut WGPUChainedStruct,
    pub key: WGPUStringView,
    pub value: f64,
}
impl Default for WGPUConstantEntry {
    fn default() -> Self {
        // SAFETY: every field is an integer, a float, a raw pointer, an Option of a function pointer or such a
        // struct, for each of which all-zero bytes are a valid value (the Zig's std.mem.zeroes)
        unsafe { std::mem::zeroed() }
    }
}
#[repr(C)]
#[derive(Clone, Copy)]
pub struct WGPUDepthStencilState {
    pub nextInChain: *mut WGPUChainedStruct,
    pub format: WGPUTextureFormat,
    pub depthWriteEnabled: WGPUOptionalBool,
    pub depthCompare: WGPUCompareFunction,
    pub stencilFront: WGPUStencilFaceState,
    pub stencilBack: WGPUStencilFaceState,
    pub stencilReadMask: u32,
    pub stencilWriteMask: u32,
    pub depthBias: i32,
    pub depthBiasSlopeScale: f32,
    pub depthBiasClamp: f32,
}
impl Default for WGPUDepthStencilState {
    fn default() -> Self {
        // SAFETY: every field is an integer, a float, a raw pointer, an Option of a function pointer or such a
        // struct, for each of which all-zero bytes are a valid value (the Zig's std.mem.zeroes)
        unsafe { std::mem::zeroed() }
    }
}
#[repr(C)]
#[derive(Clone, Copy)]
pub struct WGPUDeviceDescriptor {
    pub nextInChain: *mut WGPUChainedStruct,
    pub label: WGPUStringView,
    pub requiredFeatureCount: usize,
    pub requiredFeatures: *const WGPUFeatureName,
    pub requiredLimits: *const WGPULimits,
    pub defaultQueue: WGPUQueueDescriptor,
    pub deviceLostCallbackInfo: WGPUDeviceLostCallbackInfo,
    pub uncapturedErrorCallbackInfo: WGPUUncapturedErrorCallbackInfo,
}
impl Default for WGPUDeviceDescriptor {
    fn default() -> Self {
        // SAFETY: every field is an integer, a float, a raw pointer, an Option of a function pointer or such a
        // struct, for each of which all-zero bytes are a valid value (the Zig's std.mem.zeroes)
        unsafe { std::mem::zeroed() }
    }
}
#[repr(C)]
#[derive(Clone, Copy)]
pub struct WGPUDeviceLostCallbackInfo {
    pub nextInChain: *mut WGPUChainedStruct,
    pub mode: WGPUCallbackMode,
    pub callback: WGPUDeviceLostCallback,
    pub userdata1: *mut c_void,
    pub userdata2: *mut c_void,
}
impl Default for WGPUDeviceLostCallbackInfo {
    fn default() -> Self {
        // SAFETY: every field is an integer, a float, a raw pointer, an Option of a function pointer or such a
        // struct, for each of which all-zero bytes are a valid value (the Zig's std.mem.zeroes)
        unsafe { std::mem::zeroed() }
    }
}
#[repr(C)]
#[derive(Clone, Copy)]
pub struct WGPUExtent3D {
    pub width: u32,
    pub height: u32,
    pub depthOrArrayLayers: u32,
}
impl Default for WGPUExtent3D {
    fn default() -> Self {
        // SAFETY: every field is an integer, a float, a raw pointer, an Option of a function pointer or such a
        // struct, for each of which all-zero bytes are a valid value (the Zig's std.mem.zeroes)
        unsafe { std::mem::zeroed() }
    }
}
#[repr(C)]
#[derive(Clone, Copy)]
pub struct WGPUFragmentState {
    pub nextInChain: *mut WGPUChainedStruct,
    pub module: WGPUShaderModule,
    pub entryPoint: WGPUStringView,
    pub constantCount: usize,
    pub constants: *const WGPUConstantEntry,
    pub targetCount: usize,
    pub targets: *const WGPUColorTargetState,
}
impl Default for WGPUFragmentState {
    fn default() -> Self {
        // SAFETY: every field is an integer, a float, a raw pointer, an Option of a function pointer or such a
        // struct, for each of which all-zero bytes are a valid value (the Zig's std.mem.zeroes)
        unsafe { std::mem::zeroed() }
    }
}
#[repr(C)]
#[derive(Clone, Copy)]
pub struct WGPUFuture {
    pub id: u64,
}
impl Default for WGPUFuture {
    fn default() -> Self {
        // SAFETY: every field is an integer, a float, a raw pointer, an Option of a function pointer or such a
        // struct, for each of which all-zero bytes are a valid value (the Zig's std.mem.zeroes)
        unsafe { std::mem::zeroed() }
    }
}
#[repr(C)]
#[derive(Clone, Copy)]
pub struct WGPUInstanceDescriptor {
    pub nextInChain: *mut WGPUChainedStruct,
    pub requiredFeatureCount: usize,
    pub requiredFeatures: *const WGPUInstanceFeatureName,
    pub requiredLimits: *const WGPUInstanceLimits,
}
impl Default for WGPUInstanceDescriptor {
    fn default() -> Self {
        // SAFETY: every field is an integer, a float, a raw pointer, an Option of a function pointer or such a
        // struct, for each of which all-zero bytes are a valid value (the Zig's std.mem.zeroes)
        unsafe { std::mem::zeroed() }
    }
}
#[repr(C)]
#[derive(Clone, Copy)]
pub struct WGPUInstanceEnumerateAdapterOptions {
    pub nextInChain: *const WGPUChainedStruct,
    pub backends: WGPUInstanceBackend,
}
impl Default for WGPUInstanceEnumerateAdapterOptions {
    fn default() -> Self {
        // SAFETY: every field is an integer, a float, a raw pointer, an Option of a function pointer or such a
        // struct, for each of which all-zero bytes are a valid value (the Zig's std.mem.zeroes)
        unsafe { std::mem::zeroed() }
    }
}
#[repr(C)]
#[derive(Clone, Copy)]
pub struct WGPUInstanceExtras {
    pub chain: WGPUChainedStruct,
    pub backends: WGPUInstanceBackend,
    pub flags: WGPUInstanceFlag,
    pub dx12ShaderCompiler: WGPUDx12Compiler,
    pub gles3MinorVersion: WGPUGles3MinorVersion,
    pub glFenceBehaviour: WGPUGLFenceBehaviour,
    pub dxcPath: WGPUStringView,
    pub dxcMaxShaderModel: WGPUDxcMaxShaderModel,
    pub dx12PresentationSystem: WGPUDx12SwapchainKind,
    pub budgetForDeviceCreation: *const u8,
    pub budgetForDeviceLoss: *const u8,
    pub displayHandle: WGPUNativeDisplayHandle,
}
impl Default for WGPUInstanceExtras {
    fn default() -> Self {
        // SAFETY: every field is an integer, a float, a raw pointer, an Option of a function pointer or such a
        // struct, for each of which all-zero bytes are a valid value (the Zig's std.mem.zeroes)
        unsafe { std::mem::zeroed() }
    }
}
#[repr(C)]
#[derive(Clone, Copy)]
pub struct WGPUInstanceLimits {
    pub nextInChain: *mut WGPUChainedStruct,
    pub timedWaitAnyMaxCount: usize,
}
impl Default for WGPUInstanceLimits {
    fn default() -> Self {
        // SAFETY: every field is an integer, a float, a raw pointer, an Option of a function pointer or such a
        // struct, for each of which all-zero bytes are a valid value (the Zig's std.mem.zeroes)
        unsafe { std::mem::zeroed() }
    }
}
#[repr(C)]
#[derive(Clone, Copy)]
pub struct WGPULimits {
    pub nextInChain: *mut WGPUChainedStruct,
    pub maxTextureDimension1D: u32,
    pub maxTextureDimension2D: u32,
    pub maxTextureDimension3D: u32,
    pub maxTextureArrayLayers: u32,
    pub maxBindGroups: u32,
    pub maxBindGroupsPlusVertexBuffers: u32,
    pub maxBindingsPerBindGroup: u32,
    pub maxDynamicUniformBuffersPerPipelineLayout: u32,
    pub maxDynamicStorageBuffersPerPipelineLayout: u32,
    pub maxSampledTexturesPerShaderStage: u32,
    pub maxSamplersPerShaderStage: u32,
    pub maxStorageBuffersPerShaderStage: u32,
    pub maxStorageTexturesPerShaderStage: u32,
    pub maxUniformBuffersPerShaderStage: u32,
    pub maxUniformBufferBindingSize: u64,
    pub maxStorageBufferBindingSize: u64,
    pub minUniformBufferOffsetAlignment: u32,
    pub minStorageBufferOffsetAlignment: u32,
    pub maxVertexBuffers: u32,
    pub maxBufferSize: u64,
    pub maxVertexAttributes: u32,
    pub maxVertexBufferArrayStride: u32,
    pub maxInterStageShaderVariables: u32,
    pub maxColorAttachments: u32,
    pub maxColorAttachmentBytesPerSample: u32,
    pub maxComputeWorkgroupStorageSize: u32,
    pub maxComputeInvocationsPerWorkgroup: u32,
    pub maxComputeWorkgroupSizeX: u32,
    pub maxComputeWorkgroupSizeY: u32,
    pub maxComputeWorkgroupSizeZ: u32,
    pub maxComputeWorkgroupsPerDimension: u32,
    pub maxImmediateSize: u32,
}
impl Default for WGPULimits {
    fn default() -> Self {
        // SAFETY: every field is an integer, a float, a raw pointer, an Option of a function pointer or such a
        // struct, for each of which all-zero bytes are a valid value (the Zig's std.mem.zeroes)
        unsafe { std::mem::zeroed() }
    }
}
#[repr(C)]
#[derive(Clone, Copy)]
pub struct WGPUMultisampleState {
    pub nextInChain: *mut WGPUChainedStruct,
    pub count: u32,
    pub mask: u32,
    pub alphaToCoverageEnabled: WGPUBool,
}
impl Default for WGPUMultisampleState {
    fn default() -> Self {
        // SAFETY: every field is an integer, a float, a raw pointer, an Option of a function pointer or such a
        // struct, for each of which all-zero bytes are a valid value (the Zig's std.mem.zeroes)
        unsafe { std::mem::zeroed() }
    }
}
#[repr(C)]
#[derive(Clone, Copy)]
pub struct WGPUNativeDisplayHandle {
    pub r#type: WGPUNativeDisplayHandleType,
    pub xlib: WGPUXlibDisplayHandle,
    pub xcb: WGPUXcbDisplayHandle,
    pub wayland: WGPUWaylandDisplayHandle,
}
impl Default for WGPUNativeDisplayHandle {
    fn default() -> Self {
        // SAFETY: every field is an integer, a float, a raw pointer, an Option of a function pointer or such a
        // struct, for each of which all-zero bytes are a valid value (the Zig's std.mem.zeroes)
        unsafe { std::mem::zeroed() }
    }
}
#[repr(C)]
#[derive(Clone, Copy)]
pub struct WGPUOrigin3D {
    pub x: u32,
    pub y: u32,
    pub z: u32,
}
impl Default for WGPUOrigin3D {
    fn default() -> Self {
        // SAFETY: every field is an integer, a float, a raw pointer, an Option of a function pointer or such a
        // struct, for each of which all-zero bytes are a valid value (the Zig's std.mem.zeroes)
        unsafe { std::mem::zeroed() }
    }
}
#[repr(C)]
#[derive(Clone, Copy)]
pub struct WGPUPassTimestampWrites {
    pub nextInChain: *mut WGPUChainedStruct,
    pub querySet: WGPUQuerySet,
    pub beginningOfPassWriteIndex: u32,
    pub endOfPassWriteIndex: u32,
}
impl Default for WGPUPassTimestampWrites {
    fn default() -> Self {
        // SAFETY: every field is an integer, a float, a raw pointer, an Option of a function pointer or such a
        // struct, for each of which all-zero bytes are a valid value (the Zig's std.mem.zeroes)
        unsafe { std::mem::zeroed() }
    }
}
#[repr(C)]
#[derive(Clone, Copy)]
pub struct WGPUPrimitiveState {
    pub nextInChain: *mut WGPUChainedStruct,
    pub topology: WGPUPrimitiveTopology,
    pub stripIndexFormat: WGPUIndexFormat,
    pub frontFace: WGPUFrontFace,
    pub cullMode: WGPUCullMode,
    pub unclippedDepth: WGPUBool,
}
impl Default for WGPUPrimitiveState {
    fn default() -> Self {
        // SAFETY: every field is an integer, a float, a raw pointer, an Option of a function pointer or such a
        // struct, for each of which all-zero bytes are a valid value (the Zig's std.mem.zeroes)
        unsafe { std::mem::zeroed() }
    }
}
#[repr(C)]
#[derive(Clone, Copy)]
pub struct WGPUQuerySetDescriptor {
    pub nextInChain: *mut WGPUChainedStruct,
    pub label: WGPUStringView,
    pub r#type: WGPUQueryType,
    pub count: u32,
}
impl Default for WGPUQuerySetDescriptor {
    fn default() -> Self {
        // SAFETY: every field is an integer, a float, a raw pointer, an Option of a function pointer or such a
        // struct, for each of which all-zero bytes are a valid value (the Zig's std.mem.zeroes)
        unsafe { std::mem::zeroed() }
    }
}
#[repr(C)]
#[derive(Clone, Copy)]
pub struct WGPUQueueDescriptor {
    pub nextInChain: *mut WGPUChainedStruct,
    pub label: WGPUStringView,
}
impl Default for WGPUQueueDescriptor {
    fn default() -> Self {
        // SAFETY: every field is an integer, a float, a raw pointer, an Option of a function pointer or such a
        // struct, for each of which all-zero bytes are a valid value (the Zig's std.mem.zeroes)
        unsafe { std::mem::zeroed() }
    }
}
#[repr(C)]
#[derive(Clone, Copy)]
pub struct WGPURenderPassColorAttachment {
    pub nextInChain: *mut WGPUChainedStruct,
    pub view: WGPUTextureView,
    pub depthSlice: u32,
    pub resolveTarget: WGPUTextureView,
    pub loadOp: WGPULoadOp,
    pub storeOp: WGPUStoreOp,
    pub clearValue: WGPUColor,
}
impl Default for WGPURenderPassColorAttachment {
    fn default() -> Self {
        // SAFETY: every field is an integer, a float, a raw pointer, an Option of a function pointer or such a
        // struct, for each of which all-zero bytes are a valid value (the Zig's std.mem.zeroes)
        unsafe { std::mem::zeroed() }
    }
}
#[repr(C)]
#[derive(Clone, Copy)]
pub struct WGPURenderPassDepthStencilAttachment {
    pub nextInChain: *mut WGPUChainedStruct,
    pub view: WGPUTextureView,
    pub depthLoadOp: WGPULoadOp,
    pub depthStoreOp: WGPUStoreOp,
    pub depthClearValue: f32,
    pub depthReadOnly: WGPUBool,
    pub stencilLoadOp: WGPULoadOp,
    pub stencilStoreOp: WGPUStoreOp,
    pub stencilClearValue: u32,
    pub stencilReadOnly: WGPUBool,
}
impl Default for WGPURenderPassDepthStencilAttachment {
    fn default() -> Self {
        // SAFETY: every field is an integer, a float, a raw pointer, an Option of a function pointer or such a
        // struct, for each of which all-zero bytes are a valid value (the Zig's std.mem.zeroes)
        unsafe { std::mem::zeroed() }
    }
}
#[repr(C)]
#[derive(Clone, Copy)]
pub struct WGPURenderPassDescriptor {
    pub nextInChain: *mut WGPUChainedStruct,
    pub label: WGPUStringView,
    pub colorAttachmentCount: usize,
    pub colorAttachments: *const WGPURenderPassColorAttachment,
    pub depthStencilAttachment: *const WGPURenderPassDepthStencilAttachment,
    pub occlusionQuerySet: WGPUQuerySet,
    pub timestampWrites: *const WGPUPassTimestampWrites,
}
impl Default for WGPURenderPassDescriptor {
    fn default() -> Self {
        // SAFETY: every field is an integer, a float, a raw pointer, an Option of a function pointer or such a
        // struct, for each of which all-zero bytes are a valid value (the Zig's std.mem.zeroes)
        unsafe { std::mem::zeroed() }
    }
}
#[repr(C)]
#[derive(Clone, Copy)]
pub struct WGPURenderPipelineDescriptor {
    pub nextInChain: *mut WGPUChainedStruct,
    pub label: WGPUStringView,
    pub layout: WGPUPipelineLayout,
    pub vertex: WGPUVertexState,
    pub primitive: WGPUPrimitiveState,
    pub depthStencil: *const WGPUDepthStencilState,
    pub multisample: WGPUMultisampleState,
    pub fragment: *const WGPUFragmentState,
}
impl Default for WGPURenderPipelineDescriptor {
    fn default() -> Self {
        // SAFETY: every field is an integer, a float, a raw pointer, an Option of a function pointer or such a
        // struct, for each of which all-zero bytes are a valid value (the Zig's std.mem.zeroes)
        unsafe { std::mem::zeroed() }
    }
}
#[repr(C)]
#[derive(Clone, Copy)]
pub struct WGPURequestDeviceCallbackInfo {
    pub nextInChain: *mut WGPUChainedStruct,
    pub mode: WGPUCallbackMode,
    pub callback: WGPURequestDeviceCallback,
    pub userdata1: *mut c_void,
    pub userdata2: *mut c_void,
}
impl Default for WGPURequestDeviceCallbackInfo {
    fn default() -> Self {
        // SAFETY: every field is an integer, a float, a raw pointer, an Option of a function pointer or such a
        // struct, for each of which all-zero bytes are a valid value (the Zig's std.mem.zeroes)
        unsafe { std::mem::zeroed() }
    }
}
#[repr(C)]
#[derive(Clone, Copy)]
pub struct WGPUSamplerDescriptor {
    pub nextInChain: *mut WGPUChainedStruct,
    pub label: WGPUStringView,
    pub addressModeU: WGPUAddressMode,
    pub addressModeV: WGPUAddressMode,
    pub addressModeW: WGPUAddressMode,
    pub magFilter: WGPUFilterMode,
    pub minFilter: WGPUFilterMode,
    pub mipmapFilter: WGPUMipmapFilterMode,
    pub lodMinClamp: f32,
    pub lodMaxClamp: f32,
    pub compare: WGPUCompareFunction,
    pub maxAnisotropy: u16,
}
impl Default for WGPUSamplerDescriptor {
    fn default() -> Self {
        // SAFETY: every field is an integer, a float, a raw pointer, an Option of a function pointer or such a
        // struct, for each of which all-zero bytes are a valid value (the Zig's std.mem.zeroes)
        unsafe { std::mem::zeroed() }
    }
}
#[repr(C)]
#[derive(Clone, Copy)]
pub struct WGPUShaderModuleDescriptor {
    pub nextInChain: *mut WGPUChainedStruct,
    pub label: WGPUStringView,
}
impl Default for WGPUShaderModuleDescriptor {
    fn default() -> Self {
        // SAFETY: every field is an integer, a float, a raw pointer, an Option of a function pointer or such a
        // struct, for each of which all-zero bytes are a valid value (the Zig's std.mem.zeroes)
        unsafe { std::mem::zeroed() }
    }
}
#[repr(C)]
#[derive(Clone, Copy)]
pub struct WGPUShaderSourceWGSL {
    pub chain: WGPUChainedStruct,
    pub code: WGPUStringView,
}
impl Default for WGPUShaderSourceWGSL {
    fn default() -> Self {
        // SAFETY: every field is an integer, a float, a raw pointer, an Option of a function pointer or such a
        // struct, for each of which all-zero bytes are a valid value (the Zig's std.mem.zeroes)
        unsafe { std::mem::zeroed() }
    }
}
#[repr(C)]
#[derive(Clone, Copy)]
pub struct WGPUStencilFaceState {
    pub compare: WGPUCompareFunction,
    pub failOp: WGPUStencilOperation,
    pub depthFailOp: WGPUStencilOperation,
    pub passOp: WGPUStencilOperation,
}
impl Default for WGPUStencilFaceState {
    fn default() -> Self {
        // SAFETY: every field is an integer, a float, a raw pointer, an Option of a function pointer or such a
        // struct, for each of which all-zero bytes are a valid value (the Zig's std.mem.zeroes)
        unsafe { std::mem::zeroed() }
    }
}
#[repr(C)]
#[derive(Clone, Copy)]
pub struct WGPUStringView {
    pub data: *const c_char,
    pub length: usize,
}
impl Default for WGPUStringView {
    fn default() -> Self {
        // SAFETY: every field is an integer, a float, a raw pointer, an Option of a function pointer or such a
        // struct, for each of which all-zero bytes are a valid value (the Zig's std.mem.zeroes)
        unsafe { std::mem::zeroed() }
    }
}
#[repr(C)]
#[derive(Clone, Copy)]
pub struct WGPUSurfaceCapabilities {
    pub nextInChain: *mut WGPUChainedStruct,
    pub usages: WGPUTextureUsage,
    pub formatCount: usize,
    pub formats: *const WGPUTextureFormat,
    pub presentModeCount: usize,
    pub presentModes: *const WGPUPresentMode,
    pub alphaModeCount: usize,
    pub alphaModes: *const WGPUCompositeAlphaMode,
}
impl Default for WGPUSurfaceCapabilities {
    fn default() -> Self {
        // SAFETY: every field is an integer, a float, a raw pointer, an Option of a function pointer or such a
        // struct, for each of which all-zero bytes are a valid value (the Zig's std.mem.zeroes)
        unsafe { std::mem::zeroed() }
    }
}
#[repr(C)]
#[derive(Clone, Copy)]
pub struct WGPUSurfaceConfiguration {
    pub nextInChain: *mut WGPUChainedStruct,
    pub device: WGPUDevice,
    pub format: WGPUTextureFormat,
    pub usage: WGPUTextureUsage,
    pub width: u32,
    pub height: u32,
    pub viewFormatCount: usize,
    pub viewFormats: *const WGPUTextureFormat,
    pub alphaMode: WGPUCompositeAlphaMode,
    pub presentMode: WGPUPresentMode,
}
impl Default for WGPUSurfaceConfiguration {
    fn default() -> Self {
        // SAFETY: every field is an integer, a float, a raw pointer, an Option of a function pointer or such a
        // struct, for each of which all-zero bytes are a valid value (the Zig's std.mem.zeroes)
        unsafe { std::mem::zeroed() }
    }
}
#[repr(C)]
#[derive(Clone, Copy)]
pub struct WGPUSurfaceDescriptor {
    pub nextInChain: *mut WGPUChainedStruct,
    pub label: WGPUStringView,
}
impl Default for WGPUSurfaceDescriptor {
    fn default() -> Self {
        // SAFETY: every field is an integer, a float, a raw pointer, an Option of a function pointer or such a
        // struct, for each of which all-zero bytes are a valid value (the Zig's std.mem.zeroes)
        unsafe { std::mem::zeroed() }
    }
}
#[repr(C)]
#[derive(Clone, Copy)]
pub struct WGPUSurfaceSourceMetalLayer {
    pub chain: WGPUChainedStruct,
    pub layer: *mut c_void,
}
impl Default for WGPUSurfaceSourceMetalLayer {
    fn default() -> Self {
        // SAFETY: every field is an integer, a float, a raw pointer, an Option of a function pointer or such a
        // struct, for each of which all-zero bytes are a valid value (the Zig's std.mem.zeroes)
        unsafe { std::mem::zeroed() }
    }
}
#[repr(C)]
#[derive(Clone, Copy)]
pub struct WGPUSurfaceSourceWindowsHWND {
    pub chain: WGPUChainedStruct,
    pub hinstance: *mut c_void,
    pub hwnd: *mut c_void,
}
impl Default for WGPUSurfaceSourceWindowsHWND {
    fn default() -> Self {
        // SAFETY: every field is an integer, a float, a raw pointer, an Option of a function pointer or such a
        // struct, for each of which all-zero bytes are a valid value (the Zig's std.mem.zeroes)
        unsafe { std::mem::zeroed() }
    }
}
#[repr(C)]
#[derive(Clone, Copy)]
pub struct WGPUSurfaceSourceXlibWindow {
    pub chain: WGPUChainedStruct,
    pub display: *mut c_void,
    pub window: u64,
}
impl Default for WGPUSurfaceSourceXlibWindow {
    fn default() -> Self {
        // SAFETY: every field is an integer, a float, a raw pointer, an Option of a function pointer or such a
        // struct, for each of which all-zero bytes are a valid value (the Zig's std.mem.zeroes)
        unsafe { std::mem::zeroed() }
    }
}
#[repr(C)]
#[derive(Clone, Copy)]
pub struct WGPUSurfaceTexture {
    pub nextInChain: *mut WGPUChainedStruct,
    pub texture: WGPUTexture,
    pub status: WGPUSurfaceGetCurrentTextureStatus,
}
impl Default for WGPUSurfaceTexture {
    fn default() -> Self {
        // SAFETY: every field is an integer, a float, a raw pointer, an Option of a function pointer or such a
        // struct, for each of which all-zero bytes are a valid value (the Zig's std.mem.zeroes)
        unsafe { std::mem::zeroed() }
    }
}
#[repr(C)]
#[derive(Clone, Copy)]
pub struct WGPUTexelCopyBufferInfo {
    pub layout: WGPUTexelCopyBufferLayout,
    pub buffer: WGPUBuffer,
}
impl Default for WGPUTexelCopyBufferInfo {
    fn default() -> Self {
        // SAFETY: every field is an integer, a float, a raw pointer, an Option of a function pointer or such a
        // struct, for each of which all-zero bytes are a valid value (the Zig's std.mem.zeroes)
        unsafe { std::mem::zeroed() }
    }
}
#[repr(C)]
#[derive(Clone, Copy)]
pub struct WGPUTexelCopyBufferLayout {
    pub offset: u64,
    pub bytesPerRow: u32,
    pub rowsPerImage: u32,
}
impl Default for WGPUTexelCopyBufferLayout {
    fn default() -> Self {
        // SAFETY: every field is an integer, a float, a raw pointer, an Option of a function pointer or such a
        // struct, for each of which all-zero bytes are a valid value (the Zig's std.mem.zeroes)
        unsafe { std::mem::zeroed() }
    }
}
#[repr(C)]
#[derive(Clone, Copy)]
pub struct WGPUTexelCopyTextureInfo {
    pub texture: WGPUTexture,
    pub mipLevel: u32,
    pub origin: WGPUOrigin3D,
    pub aspect: WGPUTextureAspect,
}
impl Default for WGPUTexelCopyTextureInfo {
    fn default() -> Self {
        // SAFETY: every field is an integer, a float, a raw pointer, an Option of a function pointer or such a
        // struct, for each of which all-zero bytes are a valid value (the Zig's std.mem.zeroes)
        unsafe { std::mem::zeroed() }
    }
}
#[repr(C)]
#[derive(Clone, Copy)]
pub struct WGPUTextureDescriptor {
    pub nextInChain: *mut WGPUChainedStruct,
    pub label: WGPUStringView,
    pub usage: WGPUTextureUsage,
    pub dimension: WGPUTextureDimension,
    pub size: WGPUExtent3D,
    pub format: WGPUTextureFormat,
    pub mipLevelCount: u32,
    pub sampleCount: u32,
    pub viewFormatCount: usize,
    pub viewFormats: *const WGPUTextureFormat,
}
impl Default for WGPUTextureDescriptor {
    fn default() -> Self {
        // SAFETY: every field is an integer, a float, a raw pointer, an Option of a function pointer or such a
        // struct, for each of which all-zero bytes are a valid value (the Zig's std.mem.zeroes)
        unsafe { std::mem::zeroed() }
    }
}
#[repr(C)]
#[derive(Clone, Copy)]
pub struct WGPUTextureViewDescriptor {
    pub nextInChain: *mut WGPUChainedStruct,
    pub label: WGPUStringView,
    pub format: WGPUTextureFormat,
    pub dimension: WGPUTextureViewDimension,
    pub baseMipLevel: u32,
    pub mipLevelCount: u32,
    pub baseArrayLayer: u32,
    pub arrayLayerCount: u32,
    pub aspect: WGPUTextureAspect,
    pub usage: WGPUTextureUsage,
}
impl Default for WGPUTextureViewDescriptor {
    fn default() -> Self {
        // SAFETY: every field is an integer, a float, a raw pointer, an Option of a function pointer or such a
        // struct, for each of which all-zero bytes are a valid value (the Zig's std.mem.zeroes)
        unsafe { std::mem::zeroed() }
    }
}
#[repr(C)]
#[derive(Clone, Copy)]
pub struct WGPUUncapturedErrorCallbackInfo {
    pub nextInChain: *mut WGPUChainedStruct,
    pub callback: WGPUUncapturedErrorCallback,
    pub userdata1: *mut c_void,
    pub userdata2: *mut c_void,
}
impl Default for WGPUUncapturedErrorCallbackInfo {
    fn default() -> Self {
        // SAFETY: every field is an integer, a float, a raw pointer, an Option of a function pointer or such a
        // struct, for each of which all-zero bytes are a valid value (the Zig's std.mem.zeroes)
        unsafe { std::mem::zeroed() }
    }
}
#[repr(C)]
#[derive(Clone, Copy)]
pub struct WGPUVertexAttribute {
    pub nextInChain: *mut WGPUChainedStruct,
    pub format: WGPUVertexFormat,
    pub offset: u64,
    pub shaderLocation: u32,
}
impl Default for WGPUVertexAttribute {
    fn default() -> Self {
        // SAFETY: every field is an integer, a float, a raw pointer, an Option of a function pointer or such a
        // struct, for each of which all-zero bytes are a valid value (the Zig's std.mem.zeroes)
        unsafe { std::mem::zeroed() }
    }
}
#[repr(C)]
#[derive(Clone, Copy)]
pub struct WGPUVertexBufferLayout {
    pub nextInChain: *mut WGPUChainedStruct,
    pub stepMode: WGPUVertexStepMode,
    pub arrayStride: u64,
    pub attributeCount: usize,
    pub attributes: *const WGPUVertexAttribute,
}
impl Default for WGPUVertexBufferLayout {
    fn default() -> Self {
        // SAFETY: every field is an integer, a float, a raw pointer, an Option of a function pointer or such a
        // struct, for each of which all-zero bytes are a valid value (the Zig's std.mem.zeroes)
        unsafe { std::mem::zeroed() }
    }
}
#[repr(C)]
#[derive(Clone, Copy)]
pub struct WGPUVertexState {
    pub nextInChain: *mut WGPUChainedStruct,
    pub module: WGPUShaderModule,
    pub entryPoint: WGPUStringView,
    pub constantCount: usize,
    pub constants: *const WGPUConstantEntry,
    pub bufferCount: usize,
    pub buffers: *const WGPUVertexBufferLayout,
}
impl Default for WGPUVertexState {
    fn default() -> Self {
        // SAFETY: every field is an integer, a float, a raw pointer, an Option of a function pointer or such a
        // struct, for each of which all-zero bytes are a valid value (the Zig's std.mem.zeroes)
        unsafe { std::mem::zeroed() }
    }
}
#[repr(C)]
#[derive(Clone, Copy)]
pub struct WGPUWaylandDisplayHandle {
    pub display: *mut c_void,
}
impl Default for WGPUWaylandDisplayHandle {
    fn default() -> Self {
        // SAFETY: every field is an integer, a float, a raw pointer, an Option of a function pointer or such a
        // struct, for each of which all-zero bytes are a valid value (the Zig's std.mem.zeroes)
        unsafe { std::mem::zeroed() }
    }
}
#[repr(C)]
#[derive(Clone, Copy)]
pub struct WGPUXcbDisplayHandle {
    pub connection: *mut c_void,
    pub screen: c_int,
}
impl Default for WGPUXcbDisplayHandle {
    fn default() -> Self {
        // SAFETY: every field is an integer, a float, a raw pointer, an Option of a function pointer or such a
        // struct, for each of which all-zero bytes are a valid value (the Zig's std.mem.zeroes)
        unsafe { std::mem::zeroed() }
    }
}
#[repr(C)]
#[derive(Clone, Copy)]
pub struct WGPUXlibDisplayHandle {
    pub display: *mut c_void,
    pub screen: c_int,
}
impl Default for WGPUXlibDisplayHandle {
    fn default() -> Self {
        // SAFETY: every field is an integer, a float, a raw pointer, an Option of a function pointer or such a
        // struct, for each of which all-zero bytes are a valid value (the Zig's std.mem.zeroes)
        unsafe { std::mem::zeroed() }
    }
}

// ---- the 71 functions of gpu.zig's Fns, their types -----------------------------------------------------------------
pub type PFN_wgpuCreateInstance = unsafe extern "C" fn(descriptor: *const WGPUInstanceDescriptor) -> WGPUInstance;
pub type PFN_wgpuInstanceRelease = unsafe extern "C" fn(instance: WGPUInstance);
pub type PFN_wgpuInstanceProcessEvents = unsafe extern "C" fn(instance: WGPUInstance);
pub type PFN_wgpuInstanceEnumerateAdapters = unsafe extern "C" fn(instance: WGPUInstance, options: *const WGPUInstanceEnumerateAdapterOptions, adapters: *mut WGPUAdapter) -> usize;
pub type PFN_wgpuAdapterGetInfo = unsafe extern "C" fn(adapter: WGPUAdapter, info: *mut WGPUAdapterInfo) -> WGPUStatus;
pub type PFN_wgpuAdapterInfoFreeMembers = unsafe extern "C" fn(adapterInfo: WGPUAdapterInfo);
pub type PFN_wgpuAdapterRequestDevice = unsafe extern "C" fn(adapter: WGPUAdapter, descriptor: *const WGPUDeviceDescriptor, callbackInfo: WGPURequestDeviceCallbackInfo) -> WGPUFuture;
pub type PFN_wgpuDeviceGetQueue = unsafe extern "C" fn(device: WGPUDevice) -> WGPUQueue;
pub type PFN_wgpuDeviceCreateBuffer = unsafe extern "C" fn(device: WGPUDevice, descriptor: *const WGPUBufferDescriptor) -> WGPUBuffer;
pub type PFN_wgpuDeviceCreateShaderModule = unsafe extern "C" fn(device: WGPUDevice, descriptor: *const WGPUShaderModuleDescriptor) -> WGPUShaderModule;
pub type PFN_wgpuDeviceCreateComputePipeline = unsafe extern "C" fn(device: WGPUDevice, descriptor: *const WGPUComputePipelineDescriptor) -> WGPUComputePipeline;
pub type PFN_wgpuDeviceCreateCommandEncoder = unsafe extern "C" fn(device: WGPUDevice, descriptor: *const WGPUCommandEncoderDescriptor) -> WGPUCommandEncoder;
pub type PFN_wgpuDeviceCreateBindGroup = unsafe extern "C" fn(device: WGPUDevice, descriptor: *const WGPUBindGroupDescriptor) -> WGPUBindGroup;
pub type PFN_wgpuDevicePoll = unsafe extern "C" fn(device: WGPUDevice, wait: WGPUBool, submissionIndex: *const WGPUSubmissionIndex) -> WGPUBool;
pub type PFN_wgpuDeviceRelease = unsafe extern "C" fn(device: WGPUDevice);
pub type PFN_wgpuDeviceDestroy = unsafe extern "C" fn(device: WGPUDevice);
pub type PFN_wgpuQueueSubmit = unsafe extern "C" fn(queue: WGPUQueue, commandCount: usize, commands: *const WGPUCommandBuffer);
pub type PFN_wgpuQueueWriteBuffer = unsafe extern "C" fn(queue: WGPUQueue, buffer: WGPUBuffer, bufferOffset: u64, data: *const c_void, size: usize);
pub type PFN_wgpuQueueRelease = unsafe extern "C" fn(queue: WGPUQueue);
pub type PFN_wgpuBufferMapAsync = unsafe extern "C" fn(buffer: WGPUBuffer, mode: WGPUMapMode, offset: usize, size: usize, callbackInfo: WGPUBufferMapCallbackInfo) -> WGPUFuture;
pub type PFN_wgpuBufferGetConstMappedRange = unsafe extern "C" fn(buffer: WGPUBuffer, offset: usize, size: usize) -> *const c_void;
pub type PFN_wgpuBufferUnmap = unsafe extern "C" fn(buffer: WGPUBuffer);
pub type PFN_wgpuBufferRelease = unsafe extern "C" fn(buffer: WGPUBuffer);
pub type PFN_wgpuShaderModuleRelease = unsafe extern "C" fn(shaderModule: WGPUShaderModule);
pub type PFN_wgpuComputePipelineGetBindGroupLayout = unsafe extern "C" fn(computePipeline: WGPUComputePipeline, groupIndex: u32) -> WGPUBindGroupLayout;
pub type PFN_wgpuComputePipelineRelease = unsafe extern "C" fn(computePipeline: WGPUComputePipeline);
pub type PFN_wgpuBindGroupLayoutRelease = unsafe extern "C" fn(bindGroupLayout: WGPUBindGroupLayout);
pub type PFN_wgpuBindGroupRelease = unsafe extern "C" fn(bindGroup: WGPUBindGroup);
pub type PFN_wgpuCommandEncoderBeginComputePass = unsafe extern "C" fn(commandEncoder: WGPUCommandEncoder, descriptor: *const WGPUComputePassDescriptor) -> WGPUComputePassEncoder;
pub type PFN_wgpuCommandEncoderCopyBufferToBuffer = unsafe extern "C" fn(commandEncoder: WGPUCommandEncoder, source: WGPUBuffer, sourceOffset: u64, destination: WGPUBuffer, destinationOffset: u64, size: u64);
pub type PFN_wgpuCommandEncoderFinish = unsafe extern "C" fn(commandEncoder: WGPUCommandEncoder, descriptor: *const WGPUCommandBufferDescriptor) -> WGPUCommandBuffer;
pub type PFN_wgpuCommandEncoderRelease = unsafe extern "C" fn(commandEncoder: WGPUCommandEncoder);
pub type PFN_wgpuComputePassEncoderSetPipeline = unsafe extern "C" fn(computePassEncoder: WGPUComputePassEncoder, pipeline: WGPUComputePipeline);
pub type PFN_wgpuComputePassEncoderSetBindGroup = unsafe extern "C" fn(computePassEncoder: WGPUComputePassEncoder, groupIndex: u32, group: WGPUBindGroup, dynamicOffsetCount: usize, dynamicOffsets: *const u32);
pub type PFN_wgpuComputePassEncoderDispatchWorkgroups = unsafe extern "C" fn(computePassEncoder: WGPUComputePassEncoder, workgroupCountX: u32, workgroupCountY: u32, workgroupCountZ: u32);
pub type PFN_wgpuComputePassEncoderEnd = unsafe extern "C" fn(computePassEncoder: WGPUComputePassEncoder);
pub type PFN_wgpuComputePassEncoderRelease = unsafe extern "C" fn(computePassEncoder: WGPUComputePassEncoder);
pub type PFN_wgpuCommandBufferRelease = unsafe extern "C" fn(commandBuffer: WGPUCommandBuffer);
pub type PFN_wgpuAdapterHasFeature = unsafe extern "C" fn(adapter: WGPUAdapter, feature: WGPUFeatureName) -> WGPUBool;
pub type PFN_wgpuDeviceCreateQuerySet = unsafe extern "C" fn(device: WGPUDevice, descriptor: *const WGPUQuerySetDescriptor) -> WGPUQuerySet;
pub type PFN_wgpuQuerySetRelease = unsafe extern "C" fn(querySet: WGPUQuerySet);
pub type PFN_wgpuCommandEncoderResolveQuerySet = unsafe extern "C" fn(commandEncoder: WGPUCommandEncoder, querySet: WGPUQuerySet, firstQuery: u32, queryCount: u32, destination: WGPUBuffer, destinationOffset: u64);
pub type PFN_wgpuQueueGetTimestampPeriod = unsafe extern "C" fn(queue: WGPUQueue) -> f32;
pub type PFN_wgpuDeviceCreateTexture = unsafe extern "C" fn(device: WGPUDevice, descriptor: *const WGPUTextureDescriptor) -> WGPUTexture;
pub type PFN_wgpuTextureCreateView = unsafe extern "C" fn(texture: WGPUTexture, descriptor: *const WGPUTextureViewDescriptor) -> WGPUTextureView;
pub type PFN_wgpuTextureViewRelease = unsafe extern "C" fn(textureView: WGPUTextureView);
pub type PFN_wgpuTextureRelease = unsafe extern "C" fn(texture: WGPUTexture);
pub type PFN_wgpuDeviceCreateSampler = unsafe extern "C" fn(device: WGPUDevice, descriptor: *const WGPUSamplerDescriptor) -> WGPUSampler;
pub type PFN_wgpuSamplerRelease = unsafe extern "C" fn(sampler: WGPUSampler);
pub type PFN_wgpuDeviceCreateRenderPipeline = unsafe extern "C" fn(device: WGPUDevice, descriptor: *const WGPURenderPipelineDescriptor) -> WGPURenderPipeline;
pub type PFN_wgpuRenderPipelineGetBindGroupLayout = unsafe extern "C" fn(renderPipeline: WGPURenderPipeline, groupIndex: u32) -> WGPUBindGroupLayout;
pub type PFN_wgpuRenderPipelineRelease = unsafe extern "C" fn(renderPipeline: WGPURenderPipeline);
pub type PFN_wgpuCommandEncoderBeginRenderPass = unsafe extern "C" fn(commandEncoder: WGPUCommandEncoder, descriptor: *const WGPURenderPassDescriptor) -> WGPURenderPassEncoder;
pub type PFN_wgpuCommandEncoderCopyTextureToBuffer = unsafe extern "C" fn(commandEncoder: WGPUCommandEncoder, source: *const WGPUTexelCopyTextureInfo, destination: *const WGPUTexelCopyBufferInfo, copySize: *const WGPUExtent3D);
pub type PFN_wgpuRenderPassEncoderSetPipeline = unsafe extern "C" fn(renderPassEncoder: WGPURenderPassEncoder, pipeline: WGPURenderPipeline);
pub type PFN_wgpuRenderPassEncoderSetBindGroup = unsafe extern "C" fn(renderPassEncoder: WGPURenderPassEncoder, groupIndex: u32, group: WGPUBindGroup, dynamicOffsetCount: usize, dynamicOffsets: *const u32);
pub type PFN_wgpuRenderPassEncoderSetVertexBuffer = unsafe extern "C" fn(renderPassEncoder: WGPURenderPassEncoder, slot: u32, buffer: WGPUBuffer, offset: u64, size: u64);
pub type PFN_wgpuRenderPassEncoderSetIndexBuffer = unsafe extern "C" fn(renderPassEncoder: WGPURenderPassEncoder, buffer: WGPUBuffer, format: WGPUIndexFormat, offset: u64, size: u64);
pub type PFN_wgpuRenderPassEncoderDraw = unsafe extern "C" fn(renderPassEncoder: WGPURenderPassEncoder, vertexCount: u32, instanceCount: u32, firstVertex: u32, firstInstance: u32);
pub type PFN_wgpuRenderPassEncoderDrawIndexed = unsafe extern "C" fn(renderPassEncoder: WGPURenderPassEncoder, indexCount: u32, instanceCount: u32, firstIndex: u32, baseVertex: i32, firstInstance: u32);
pub type PFN_wgpuRenderPassEncoderEnd = unsafe extern "C" fn(renderPassEncoder: WGPURenderPassEncoder);
pub type PFN_wgpuRenderPassEncoderRelease = unsafe extern "C" fn(renderPassEncoder: WGPURenderPassEncoder);
pub type PFN_wgpuQueueWriteTexture = unsafe extern "C" fn(queue: WGPUQueue, destination: *const WGPUTexelCopyTextureInfo, data: *const c_void, dataSize: usize, dataLayout: *const WGPUTexelCopyBufferLayout, writeSize: *const WGPUExtent3D);
pub type PFN_wgpuInstanceCreateSurface = unsafe extern "C" fn(instance: WGPUInstance, descriptor: *const WGPUSurfaceDescriptor) -> WGPUSurface;
pub type PFN_wgpuSurfaceGetCapabilities = unsafe extern "C" fn(surface: WGPUSurface, adapter: WGPUAdapter, capabilities: *mut WGPUSurfaceCapabilities) -> WGPUStatus;
pub type PFN_wgpuSurfaceCapabilitiesFreeMembers = unsafe extern "C" fn(surfaceCapabilities: WGPUSurfaceCapabilities);
pub type PFN_wgpuSurfaceConfigure = unsafe extern "C" fn(surface: WGPUSurface, config: *const WGPUSurfaceConfiguration);
pub type PFN_wgpuSurfaceUnconfigure = unsafe extern "C" fn(surface: WGPUSurface);
pub type PFN_wgpuSurfaceGetCurrentTexture = unsafe extern "C" fn(surface: WGPUSurface, surfaceTexture: *mut WGPUSurfaceTexture);
pub type PFN_wgpuSurfacePresent = unsafe extern "C" fn(surface: WGPUSurface) -> WGPUStatus;
pub type PFN_wgpuSurfaceRelease = unsafe extern "C" fn(surface: WGPUSurface);

/// gpu.zig's `Fns`: every function the group calls, resolved from the loaded library as one unit.
#[derive(Clone, Copy)]
pub struct Fns {
    pub wgpuCreateInstance: PFN_wgpuCreateInstance,
    pub wgpuInstanceRelease: PFN_wgpuInstanceRelease,
    pub wgpuInstanceProcessEvents: PFN_wgpuInstanceProcessEvents,
    pub wgpuInstanceEnumerateAdapters: PFN_wgpuInstanceEnumerateAdapters,
    pub wgpuAdapterGetInfo: PFN_wgpuAdapterGetInfo,
    pub wgpuAdapterInfoFreeMembers: PFN_wgpuAdapterInfoFreeMembers,
    pub wgpuAdapterRequestDevice: PFN_wgpuAdapterRequestDevice,
    pub wgpuDeviceGetQueue: PFN_wgpuDeviceGetQueue,
    pub wgpuDeviceCreateBuffer: PFN_wgpuDeviceCreateBuffer,
    pub wgpuDeviceCreateShaderModule: PFN_wgpuDeviceCreateShaderModule,
    pub wgpuDeviceCreateComputePipeline: PFN_wgpuDeviceCreateComputePipeline,
    pub wgpuDeviceCreateCommandEncoder: PFN_wgpuDeviceCreateCommandEncoder,
    pub wgpuDeviceCreateBindGroup: PFN_wgpuDeviceCreateBindGroup,
    pub wgpuDevicePoll: PFN_wgpuDevicePoll,
    pub wgpuDeviceRelease: PFN_wgpuDeviceRelease,
    pub wgpuDeviceDestroy: PFN_wgpuDeviceDestroy,
    pub wgpuQueueSubmit: PFN_wgpuQueueSubmit,
    pub wgpuQueueWriteBuffer: PFN_wgpuQueueWriteBuffer,
    pub wgpuQueueRelease: PFN_wgpuQueueRelease,
    pub wgpuBufferMapAsync: PFN_wgpuBufferMapAsync,
    pub wgpuBufferGetConstMappedRange: PFN_wgpuBufferGetConstMappedRange,
    pub wgpuBufferUnmap: PFN_wgpuBufferUnmap,
    pub wgpuBufferRelease: PFN_wgpuBufferRelease,
    pub wgpuShaderModuleRelease: PFN_wgpuShaderModuleRelease,
    pub wgpuComputePipelineGetBindGroupLayout: PFN_wgpuComputePipelineGetBindGroupLayout,
    pub wgpuComputePipelineRelease: PFN_wgpuComputePipelineRelease,
    pub wgpuBindGroupLayoutRelease: PFN_wgpuBindGroupLayoutRelease,
    pub wgpuBindGroupRelease: PFN_wgpuBindGroupRelease,
    pub wgpuCommandEncoderBeginComputePass: PFN_wgpuCommandEncoderBeginComputePass,
    pub wgpuCommandEncoderCopyBufferToBuffer: PFN_wgpuCommandEncoderCopyBufferToBuffer,
    pub wgpuCommandEncoderFinish: PFN_wgpuCommandEncoderFinish,
    pub wgpuCommandEncoderRelease: PFN_wgpuCommandEncoderRelease,
    pub wgpuComputePassEncoderSetPipeline: PFN_wgpuComputePassEncoderSetPipeline,
    pub wgpuComputePassEncoderSetBindGroup: PFN_wgpuComputePassEncoderSetBindGroup,
    pub wgpuComputePassEncoderDispatchWorkgroups: PFN_wgpuComputePassEncoderDispatchWorkgroups,
    pub wgpuComputePassEncoderEnd: PFN_wgpuComputePassEncoderEnd,
    pub wgpuComputePassEncoderRelease: PFN_wgpuComputePassEncoderRelease,
    pub wgpuCommandBufferRelease: PFN_wgpuCommandBufferRelease,
    pub wgpuAdapterHasFeature: PFN_wgpuAdapterHasFeature,
    pub wgpuDeviceCreateQuerySet: PFN_wgpuDeviceCreateQuerySet,
    pub wgpuQuerySetRelease: PFN_wgpuQuerySetRelease,
    pub wgpuCommandEncoderResolveQuerySet: PFN_wgpuCommandEncoderResolveQuerySet,
    pub wgpuQueueGetTimestampPeriod: PFN_wgpuQueueGetTimestampPeriod,
    pub wgpuDeviceCreateTexture: PFN_wgpuDeviceCreateTexture,
    pub wgpuTextureCreateView: PFN_wgpuTextureCreateView,
    pub wgpuTextureViewRelease: PFN_wgpuTextureViewRelease,
    pub wgpuTextureRelease: PFN_wgpuTextureRelease,
    pub wgpuDeviceCreateSampler: PFN_wgpuDeviceCreateSampler,
    pub wgpuSamplerRelease: PFN_wgpuSamplerRelease,
    pub wgpuDeviceCreateRenderPipeline: PFN_wgpuDeviceCreateRenderPipeline,
    pub wgpuRenderPipelineGetBindGroupLayout: PFN_wgpuRenderPipelineGetBindGroupLayout,
    pub wgpuRenderPipelineRelease: PFN_wgpuRenderPipelineRelease,
    pub wgpuCommandEncoderBeginRenderPass: PFN_wgpuCommandEncoderBeginRenderPass,
    pub wgpuCommandEncoderCopyTextureToBuffer: PFN_wgpuCommandEncoderCopyTextureToBuffer,
    pub wgpuRenderPassEncoderSetPipeline: PFN_wgpuRenderPassEncoderSetPipeline,
    pub wgpuRenderPassEncoderSetBindGroup: PFN_wgpuRenderPassEncoderSetBindGroup,
    pub wgpuRenderPassEncoderSetVertexBuffer: PFN_wgpuRenderPassEncoderSetVertexBuffer,
    pub wgpuRenderPassEncoderSetIndexBuffer: PFN_wgpuRenderPassEncoderSetIndexBuffer,
    pub wgpuRenderPassEncoderDraw: PFN_wgpuRenderPassEncoderDraw,
    pub wgpuRenderPassEncoderDrawIndexed: PFN_wgpuRenderPassEncoderDrawIndexed,
    pub wgpuRenderPassEncoderEnd: PFN_wgpuRenderPassEncoderEnd,
    pub wgpuRenderPassEncoderRelease: PFN_wgpuRenderPassEncoderRelease,
    pub wgpuQueueWriteTexture: PFN_wgpuQueueWriteTexture,
    pub wgpuInstanceCreateSurface: PFN_wgpuInstanceCreateSurface,
    pub wgpuSurfaceGetCapabilities: PFN_wgpuSurfaceGetCapabilities,
    pub wgpuSurfaceCapabilitiesFreeMembers: PFN_wgpuSurfaceCapabilitiesFreeMembers,
    pub wgpuSurfaceConfigure: PFN_wgpuSurfaceConfigure,
    pub wgpuSurfaceUnconfigure: PFN_wgpuSurfaceUnconfigure,
    pub wgpuSurfaceGetCurrentTexture: PFN_wgpuSurfaceGetCurrentTexture,
    pub wgpuSurfacePresent: PFN_wgpuSurfacePresent,
    pub wgpuSurfaceRelease: PFN_wgpuSurfaceRelease,
}

impl Fns {
    /// Every field resolved through `lookup` (the symbol's address, or null), or None when one is missing: no
    /// half-loaded table, as gpu.zig's loadWgpu.
    ///
    /// # Safety
    /// `lookup` answers, for a name, the address of that exported symbol of a library that stays loaded for the
    /// life of the process, and that library is wgpu-native v29.0.1.1, whose functions have these types.
    pub unsafe fn resolve(lookup: &dyn Fn(&std::ffi::CStr) -> *const c_void) -> Option<Fns> {
        Some(Fns {
            wgpuCreateInstance: {
                let p = lookup(c"wgpuCreateInstance");
                if p.is_null() {
                    return None;
                }
                // SAFETY: p is the address of the exported function of this name, whose type is this one
                unsafe { std::mem::transmute::<*const c_void, PFN_wgpuCreateInstance>(p) }
            },
            wgpuInstanceRelease: {
                let p = lookup(c"wgpuInstanceRelease");
                if p.is_null() {
                    return None;
                }
                // SAFETY: p is the address of the exported function of this name, whose type is this one
                unsafe { std::mem::transmute::<*const c_void, PFN_wgpuInstanceRelease>(p) }
            },
            wgpuInstanceProcessEvents: {
                let p = lookup(c"wgpuInstanceProcessEvents");
                if p.is_null() {
                    return None;
                }
                // SAFETY: p is the address of the exported function of this name, whose type is this one
                unsafe { std::mem::transmute::<*const c_void, PFN_wgpuInstanceProcessEvents>(p) }
            },
            wgpuInstanceEnumerateAdapters: {
                let p = lookup(c"wgpuInstanceEnumerateAdapters");
                if p.is_null() {
                    return None;
                }
                // SAFETY: p is the address of the exported function of this name, whose type is this one
                unsafe { std::mem::transmute::<*const c_void, PFN_wgpuInstanceEnumerateAdapters>(p) }
            },
            wgpuAdapterGetInfo: {
                let p = lookup(c"wgpuAdapterGetInfo");
                if p.is_null() {
                    return None;
                }
                // SAFETY: p is the address of the exported function of this name, whose type is this one
                unsafe { std::mem::transmute::<*const c_void, PFN_wgpuAdapterGetInfo>(p) }
            },
            wgpuAdapterInfoFreeMembers: {
                let p = lookup(c"wgpuAdapterInfoFreeMembers");
                if p.is_null() {
                    return None;
                }
                // SAFETY: p is the address of the exported function of this name, whose type is this one
                unsafe { std::mem::transmute::<*const c_void, PFN_wgpuAdapterInfoFreeMembers>(p) }
            },
            wgpuAdapterRequestDevice: {
                let p = lookup(c"wgpuAdapterRequestDevice");
                if p.is_null() {
                    return None;
                }
                // SAFETY: p is the address of the exported function of this name, whose type is this one
                unsafe { std::mem::transmute::<*const c_void, PFN_wgpuAdapterRequestDevice>(p) }
            },
            wgpuDeviceGetQueue: {
                let p = lookup(c"wgpuDeviceGetQueue");
                if p.is_null() {
                    return None;
                }
                // SAFETY: p is the address of the exported function of this name, whose type is this one
                unsafe { std::mem::transmute::<*const c_void, PFN_wgpuDeviceGetQueue>(p) }
            },
            wgpuDeviceCreateBuffer: {
                let p = lookup(c"wgpuDeviceCreateBuffer");
                if p.is_null() {
                    return None;
                }
                // SAFETY: p is the address of the exported function of this name, whose type is this one
                unsafe { std::mem::transmute::<*const c_void, PFN_wgpuDeviceCreateBuffer>(p) }
            },
            wgpuDeviceCreateShaderModule: {
                let p = lookup(c"wgpuDeviceCreateShaderModule");
                if p.is_null() {
                    return None;
                }
                // SAFETY: p is the address of the exported function of this name, whose type is this one
                unsafe { std::mem::transmute::<*const c_void, PFN_wgpuDeviceCreateShaderModule>(p) }
            },
            wgpuDeviceCreateComputePipeline: {
                let p = lookup(c"wgpuDeviceCreateComputePipeline");
                if p.is_null() {
                    return None;
                }
                // SAFETY: p is the address of the exported function of this name, whose type is this one
                unsafe { std::mem::transmute::<*const c_void, PFN_wgpuDeviceCreateComputePipeline>(p) }
            },
            wgpuDeviceCreateCommandEncoder: {
                let p = lookup(c"wgpuDeviceCreateCommandEncoder");
                if p.is_null() {
                    return None;
                }
                // SAFETY: p is the address of the exported function of this name, whose type is this one
                unsafe { std::mem::transmute::<*const c_void, PFN_wgpuDeviceCreateCommandEncoder>(p) }
            },
            wgpuDeviceCreateBindGroup: {
                let p = lookup(c"wgpuDeviceCreateBindGroup");
                if p.is_null() {
                    return None;
                }
                // SAFETY: p is the address of the exported function of this name, whose type is this one
                unsafe { std::mem::transmute::<*const c_void, PFN_wgpuDeviceCreateBindGroup>(p) }
            },
            wgpuDevicePoll: {
                let p = lookup(c"wgpuDevicePoll");
                if p.is_null() {
                    return None;
                }
                // SAFETY: p is the address of the exported function of this name, whose type is this one
                unsafe { std::mem::transmute::<*const c_void, PFN_wgpuDevicePoll>(p) }
            },
            wgpuDeviceRelease: {
                let p = lookup(c"wgpuDeviceRelease");
                if p.is_null() {
                    return None;
                }
                // SAFETY: p is the address of the exported function of this name, whose type is this one
                unsafe { std::mem::transmute::<*const c_void, PFN_wgpuDeviceRelease>(p) }
            },
            wgpuDeviceDestroy: {
                let p = lookup(c"wgpuDeviceDestroy");
                if p.is_null() {
                    return None;
                }
                // SAFETY: p is the address of the exported function of this name, whose type is this one
                unsafe { std::mem::transmute::<*const c_void, PFN_wgpuDeviceDestroy>(p) }
            },
            wgpuQueueSubmit: {
                let p = lookup(c"wgpuQueueSubmit");
                if p.is_null() {
                    return None;
                }
                // SAFETY: p is the address of the exported function of this name, whose type is this one
                unsafe { std::mem::transmute::<*const c_void, PFN_wgpuQueueSubmit>(p) }
            },
            wgpuQueueWriteBuffer: {
                let p = lookup(c"wgpuQueueWriteBuffer");
                if p.is_null() {
                    return None;
                }
                // SAFETY: p is the address of the exported function of this name, whose type is this one
                unsafe { std::mem::transmute::<*const c_void, PFN_wgpuQueueWriteBuffer>(p) }
            },
            wgpuQueueRelease: {
                let p = lookup(c"wgpuQueueRelease");
                if p.is_null() {
                    return None;
                }
                // SAFETY: p is the address of the exported function of this name, whose type is this one
                unsafe { std::mem::transmute::<*const c_void, PFN_wgpuQueueRelease>(p) }
            },
            wgpuBufferMapAsync: {
                let p = lookup(c"wgpuBufferMapAsync");
                if p.is_null() {
                    return None;
                }
                // SAFETY: p is the address of the exported function of this name, whose type is this one
                unsafe { std::mem::transmute::<*const c_void, PFN_wgpuBufferMapAsync>(p) }
            },
            wgpuBufferGetConstMappedRange: {
                let p = lookup(c"wgpuBufferGetConstMappedRange");
                if p.is_null() {
                    return None;
                }
                // SAFETY: p is the address of the exported function of this name, whose type is this one
                unsafe { std::mem::transmute::<*const c_void, PFN_wgpuBufferGetConstMappedRange>(p) }
            },
            wgpuBufferUnmap: {
                let p = lookup(c"wgpuBufferUnmap");
                if p.is_null() {
                    return None;
                }
                // SAFETY: p is the address of the exported function of this name, whose type is this one
                unsafe { std::mem::transmute::<*const c_void, PFN_wgpuBufferUnmap>(p) }
            },
            wgpuBufferRelease: {
                let p = lookup(c"wgpuBufferRelease");
                if p.is_null() {
                    return None;
                }
                // SAFETY: p is the address of the exported function of this name, whose type is this one
                unsafe { std::mem::transmute::<*const c_void, PFN_wgpuBufferRelease>(p) }
            },
            wgpuShaderModuleRelease: {
                let p = lookup(c"wgpuShaderModuleRelease");
                if p.is_null() {
                    return None;
                }
                // SAFETY: p is the address of the exported function of this name, whose type is this one
                unsafe { std::mem::transmute::<*const c_void, PFN_wgpuShaderModuleRelease>(p) }
            },
            wgpuComputePipelineGetBindGroupLayout: {
                let p = lookup(c"wgpuComputePipelineGetBindGroupLayout");
                if p.is_null() {
                    return None;
                }
                // SAFETY: p is the address of the exported function of this name, whose type is this one
                unsafe { std::mem::transmute::<*const c_void, PFN_wgpuComputePipelineGetBindGroupLayout>(p) }
            },
            wgpuComputePipelineRelease: {
                let p = lookup(c"wgpuComputePipelineRelease");
                if p.is_null() {
                    return None;
                }
                // SAFETY: p is the address of the exported function of this name, whose type is this one
                unsafe { std::mem::transmute::<*const c_void, PFN_wgpuComputePipelineRelease>(p) }
            },
            wgpuBindGroupLayoutRelease: {
                let p = lookup(c"wgpuBindGroupLayoutRelease");
                if p.is_null() {
                    return None;
                }
                // SAFETY: p is the address of the exported function of this name, whose type is this one
                unsafe { std::mem::transmute::<*const c_void, PFN_wgpuBindGroupLayoutRelease>(p) }
            },
            wgpuBindGroupRelease: {
                let p = lookup(c"wgpuBindGroupRelease");
                if p.is_null() {
                    return None;
                }
                // SAFETY: p is the address of the exported function of this name, whose type is this one
                unsafe { std::mem::transmute::<*const c_void, PFN_wgpuBindGroupRelease>(p) }
            },
            wgpuCommandEncoderBeginComputePass: {
                let p = lookup(c"wgpuCommandEncoderBeginComputePass");
                if p.is_null() {
                    return None;
                }
                // SAFETY: p is the address of the exported function of this name, whose type is this one
                unsafe { std::mem::transmute::<*const c_void, PFN_wgpuCommandEncoderBeginComputePass>(p) }
            },
            wgpuCommandEncoderCopyBufferToBuffer: {
                let p = lookup(c"wgpuCommandEncoderCopyBufferToBuffer");
                if p.is_null() {
                    return None;
                }
                // SAFETY: p is the address of the exported function of this name, whose type is this one
                unsafe { std::mem::transmute::<*const c_void, PFN_wgpuCommandEncoderCopyBufferToBuffer>(p) }
            },
            wgpuCommandEncoderFinish: {
                let p = lookup(c"wgpuCommandEncoderFinish");
                if p.is_null() {
                    return None;
                }
                // SAFETY: p is the address of the exported function of this name, whose type is this one
                unsafe { std::mem::transmute::<*const c_void, PFN_wgpuCommandEncoderFinish>(p) }
            },
            wgpuCommandEncoderRelease: {
                let p = lookup(c"wgpuCommandEncoderRelease");
                if p.is_null() {
                    return None;
                }
                // SAFETY: p is the address of the exported function of this name, whose type is this one
                unsafe { std::mem::transmute::<*const c_void, PFN_wgpuCommandEncoderRelease>(p) }
            },
            wgpuComputePassEncoderSetPipeline: {
                let p = lookup(c"wgpuComputePassEncoderSetPipeline");
                if p.is_null() {
                    return None;
                }
                // SAFETY: p is the address of the exported function of this name, whose type is this one
                unsafe { std::mem::transmute::<*const c_void, PFN_wgpuComputePassEncoderSetPipeline>(p) }
            },
            wgpuComputePassEncoderSetBindGroup: {
                let p = lookup(c"wgpuComputePassEncoderSetBindGroup");
                if p.is_null() {
                    return None;
                }
                // SAFETY: p is the address of the exported function of this name, whose type is this one
                unsafe { std::mem::transmute::<*const c_void, PFN_wgpuComputePassEncoderSetBindGroup>(p) }
            },
            wgpuComputePassEncoderDispatchWorkgroups: {
                let p = lookup(c"wgpuComputePassEncoderDispatchWorkgroups");
                if p.is_null() {
                    return None;
                }
                // SAFETY: p is the address of the exported function of this name, whose type is this one
                unsafe { std::mem::transmute::<*const c_void, PFN_wgpuComputePassEncoderDispatchWorkgroups>(p) }
            },
            wgpuComputePassEncoderEnd: {
                let p = lookup(c"wgpuComputePassEncoderEnd");
                if p.is_null() {
                    return None;
                }
                // SAFETY: p is the address of the exported function of this name, whose type is this one
                unsafe { std::mem::transmute::<*const c_void, PFN_wgpuComputePassEncoderEnd>(p) }
            },
            wgpuComputePassEncoderRelease: {
                let p = lookup(c"wgpuComputePassEncoderRelease");
                if p.is_null() {
                    return None;
                }
                // SAFETY: p is the address of the exported function of this name, whose type is this one
                unsafe { std::mem::transmute::<*const c_void, PFN_wgpuComputePassEncoderRelease>(p) }
            },
            wgpuCommandBufferRelease: {
                let p = lookup(c"wgpuCommandBufferRelease");
                if p.is_null() {
                    return None;
                }
                // SAFETY: p is the address of the exported function of this name, whose type is this one
                unsafe { std::mem::transmute::<*const c_void, PFN_wgpuCommandBufferRelease>(p) }
            },
            wgpuAdapterHasFeature: {
                let p = lookup(c"wgpuAdapterHasFeature");
                if p.is_null() {
                    return None;
                }
                // SAFETY: p is the address of the exported function of this name, whose type is this one
                unsafe { std::mem::transmute::<*const c_void, PFN_wgpuAdapterHasFeature>(p) }
            },
            wgpuDeviceCreateQuerySet: {
                let p = lookup(c"wgpuDeviceCreateQuerySet");
                if p.is_null() {
                    return None;
                }
                // SAFETY: p is the address of the exported function of this name, whose type is this one
                unsafe { std::mem::transmute::<*const c_void, PFN_wgpuDeviceCreateQuerySet>(p) }
            },
            wgpuQuerySetRelease: {
                let p = lookup(c"wgpuQuerySetRelease");
                if p.is_null() {
                    return None;
                }
                // SAFETY: p is the address of the exported function of this name, whose type is this one
                unsafe { std::mem::transmute::<*const c_void, PFN_wgpuQuerySetRelease>(p) }
            },
            wgpuCommandEncoderResolveQuerySet: {
                let p = lookup(c"wgpuCommandEncoderResolveQuerySet");
                if p.is_null() {
                    return None;
                }
                // SAFETY: p is the address of the exported function of this name, whose type is this one
                unsafe { std::mem::transmute::<*const c_void, PFN_wgpuCommandEncoderResolveQuerySet>(p) }
            },
            wgpuQueueGetTimestampPeriod: {
                let p = lookup(c"wgpuQueueGetTimestampPeriod");
                if p.is_null() {
                    return None;
                }
                // SAFETY: p is the address of the exported function of this name, whose type is this one
                unsafe { std::mem::transmute::<*const c_void, PFN_wgpuQueueGetTimestampPeriod>(p) }
            },
            wgpuDeviceCreateTexture: {
                let p = lookup(c"wgpuDeviceCreateTexture");
                if p.is_null() {
                    return None;
                }
                // SAFETY: p is the address of the exported function of this name, whose type is this one
                unsafe { std::mem::transmute::<*const c_void, PFN_wgpuDeviceCreateTexture>(p) }
            },
            wgpuTextureCreateView: {
                let p = lookup(c"wgpuTextureCreateView");
                if p.is_null() {
                    return None;
                }
                // SAFETY: p is the address of the exported function of this name, whose type is this one
                unsafe { std::mem::transmute::<*const c_void, PFN_wgpuTextureCreateView>(p) }
            },
            wgpuTextureViewRelease: {
                let p = lookup(c"wgpuTextureViewRelease");
                if p.is_null() {
                    return None;
                }
                // SAFETY: p is the address of the exported function of this name, whose type is this one
                unsafe { std::mem::transmute::<*const c_void, PFN_wgpuTextureViewRelease>(p) }
            },
            wgpuTextureRelease: {
                let p = lookup(c"wgpuTextureRelease");
                if p.is_null() {
                    return None;
                }
                // SAFETY: p is the address of the exported function of this name, whose type is this one
                unsafe { std::mem::transmute::<*const c_void, PFN_wgpuTextureRelease>(p) }
            },
            wgpuDeviceCreateSampler: {
                let p = lookup(c"wgpuDeviceCreateSampler");
                if p.is_null() {
                    return None;
                }
                // SAFETY: p is the address of the exported function of this name, whose type is this one
                unsafe { std::mem::transmute::<*const c_void, PFN_wgpuDeviceCreateSampler>(p) }
            },
            wgpuSamplerRelease: {
                let p = lookup(c"wgpuSamplerRelease");
                if p.is_null() {
                    return None;
                }
                // SAFETY: p is the address of the exported function of this name, whose type is this one
                unsafe { std::mem::transmute::<*const c_void, PFN_wgpuSamplerRelease>(p) }
            },
            wgpuDeviceCreateRenderPipeline: {
                let p = lookup(c"wgpuDeviceCreateRenderPipeline");
                if p.is_null() {
                    return None;
                }
                // SAFETY: p is the address of the exported function of this name, whose type is this one
                unsafe { std::mem::transmute::<*const c_void, PFN_wgpuDeviceCreateRenderPipeline>(p) }
            },
            wgpuRenderPipelineGetBindGroupLayout: {
                let p = lookup(c"wgpuRenderPipelineGetBindGroupLayout");
                if p.is_null() {
                    return None;
                }
                // SAFETY: p is the address of the exported function of this name, whose type is this one
                unsafe { std::mem::transmute::<*const c_void, PFN_wgpuRenderPipelineGetBindGroupLayout>(p) }
            },
            wgpuRenderPipelineRelease: {
                let p = lookup(c"wgpuRenderPipelineRelease");
                if p.is_null() {
                    return None;
                }
                // SAFETY: p is the address of the exported function of this name, whose type is this one
                unsafe { std::mem::transmute::<*const c_void, PFN_wgpuRenderPipelineRelease>(p) }
            },
            wgpuCommandEncoderBeginRenderPass: {
                let p = lookup(c"wgpuCommandEncoderBeginRenderPass");
                if p.is_null() {
                    return None;
                }
                // SAFETY: p is the address of the exported function of this name, whose type is this one
                unsafe { std::mem::transmute::<*const c_void, PFN_wgpuCommandEncoderBeginRenderPass>(p) }
            },
            wgpuCommandEncoderCopyTextureToBuffer: {
                let p = lookup(c"wgpuCommandEncoderCopyTextureToBuffer");
                if p.is_null() {
                    return None;
                }
                // SAFETY: p is the address of the exported function of this name, whose type is this one
                unsafe { std::mem::transmute::<*const c_void, PFN_wgpuCommandEncoderCopyTextureToBuffer>(p) }
            },
            wgpuRenderPassEncoderSetPipeline: {
                let p = lookup(c"wgpuRenderPassEncoderSetPipeline");
                if p.is_null() {
                    return None;
                }
                // SAFETY: p is the address of the exported function of this name, whose type is this one
                unsafe { std::mem::transmute::<*const c_void, PFN_wgpuRenderPassEncoderSetPipeline>(p) }
            },
            wgpuRenderPassEncoderSetBindGroup: {
                let p = lookup(c"wgpuRenderPassEncoderSetBindGroup");
                if p.is_null() {
                    return None;
                }
                // SAFETY: p is the address of the exported function of this name, whose type is this one
                unsafe { std::mem::transmute::<*const c_void, PFN_wgpuRenderPassEncoderSetBindGroup>(p) }
            },
            wgpuRenderPassEncoderSetVertexBuffer: {
                let p = lookup(c"wgpuRenderPassEncoderSetVertexBuffer");
                if p.is_null() {
                    return None;
                }
                // SAFETY: p is the address of the exported function of this name, whose type is this one
                unsafe { std::mem::transmute::<*const c_void, PFN_wgpuRenderPassEncoderSetVertexBuffer>(p) }
            },
            wgpuRenderPassEncoderSetIndexBuffer: {
                let p = lookup(c"wgpuRenderPassEncoderSetIndexBuffer");
                if p.is_null() {
                    return None;
                }
                // SAFETY: p is the address of the exported function of this name, whose type is this one
                unsafe { std::mem::transmute::<*const c_void, PFN_wgpuRenderPassEncoderSetIndexBuffer>(p) }
            },
            wgpuRenderPassEncoderDraw: {
                let p = lookup(c"wgpuRenderPassEncoderDraw");
                if p.is_null() {
                    return None;
                }
                // SAFETY: p is the address of the exported function of this name, whose type is this one
                unsafe { std::mem::transmute::<*const c_void, PFN_wgpuRenderPassEncoderDraw>(p) }
            },
            wgpuRenderPassEncoderDrawIndexed: {
                let p = lookup(c"wgpuRenderPassEncoderDrawIndexed");
                if p.is_null() {
                    return None;
                }
                // SAFETY: p is the address of the exported function of this name, whose type is this one
                unsafe { std::mem::transmute::<*const c_void, PFN_wgpuRenderPassEncoderDrawIndexed>(p) }
            },
            wgpuRenderPassEncoderEnd: {
                let p = lookup(c"wgpuRenderPassEncoderEnd");
                if p.is_null() {
                    return None;
                }
                // SAFETY: p is the address of the exported function of this name, whose type is this one
                unsafe { std::mem::transmute::<*const c_void, PFN_wgpuRenderPassEncoderEnd>(p) }
            },
            wgpuRenderPassEncoderRelease: {
                let p = lookup(c"wgpuRenderPassEncoderRelease");
                if p.is_null() {
                    return None;
                }
                // SAFETY: p is the address of the exported function of this name, whose type is this one
                unsafe { std::mem::transmute::<*const c_void, PFN_wgpuRenderPassEncoderRelease>(p) }
            },
            wgpuQueueWriteTexture: {
                let p = lookup(c"wgpuQueueWriteTexture");
                if p.is_null() {
                    return None;
                }
                // SAFETY: p is the address of the exported function of this name, whose type is this one
                unsafe { std::mem::transmute::<*const c_void, PFN_wgpuQueueWriteTexture>(p) }
            },
            wgpuInstanceCreateSurface: {
                let p = lookup(c"wgpuInstanceCreateSurface");
                if p.is_null() {
                    return None;
                }
                // SAFETY: p is the address of the exported function of this name, whose type is this one
                unsafe { std::mem::transmute::<*const c_void, PFN_wgpuInstanceCreateSurface>(p) }
            },
            wgpuSurfaceGetCapabilities: {
                let p = lookup(c"wgpuSurfaceGetCapabilities");
                if p.is_null() {
                    return None;
                }
                // SAFETY: p is the address of the exported function of this name, whose type is this one
                unsafe { std::mem::transmute::<*const c_void, PFN_wgpuSurfaceGetCapabilities>(p) }
            },
            wgpuSurfaceCapabilitiesFreeMembers: {
                let p = lookup(c"wgpuSurfaceCapabilitiesFreeMembers");
                if p.is_null() {
                    return None;
                }
                // SAFETY: p is the address of the exported function of this name, whose type is this one
                unsafe { std::mem::transmute::<*const c_void, PFN_wgpuSurfaceCapabilitiesFreeMembers>(p) }
            },
            wgpuSurfaceConfigure: {
                let p = lookup(c"wgpuSurfaceConfigure");
                if p.is_null() {
                    return None;
                }
                // SAFETY: p is the address of the exported function of this name, whose type is this one
                unsafe { std::mem::transmute::<*const c_void, PFN_wgpuSurfaceConfigure>(p) }
            },
            wgpuSurfaceUnconfigure: {
                let p = lookup(c"wgpuSurfaceUnconfigure");
                if p.is_null() {
                    return None;
                }
                // SAFETY: p is the address of the exported function of this name, whose type is this one
                unsafe { std::mem::transmute::<*const c_void, PFN_wgpuSurfaceUnconfigure>(p) }
            },
            wgpuSurfaceGetCurrentTexture: {
                let p = lookup(c"wgpuSurfaceGetCurrentTexture");
                if p.is_null() {
                    return None;
                }
                // SAFETY: p is the address of the exported function of this name, whose type is this one
                unsafe { std::mem::transmute::<*const c_void, PFN_wgpuSurfaceGetCurrentTexture>(p) }
            },
            wgpuSurfacePresent: {
                let p = lookup(c"wgpuSurfacePresent");
                if p.is_null() {
                    return None;
                }
                // SAFETY: p is the address of the exported function of this name, whose type is this one
                unsafe { std::mem::transmute::<*const c_void, PFN_wgpuSurfacePresent>(p) }
            },
            wgpuSurfaceRelease: {
                let p = lookup(c"wgpuSurfaceRelease");
                if p.is_null() {
                    return None;
                }
                // SAFETY: p is the address of the exported function of this name, whose type is this one
                unsafe { std::mem::transmute::<*const c_void, PFN_wgpuSurfaceRelease>(p) }
            },
        })
    }
}
