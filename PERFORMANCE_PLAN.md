# Gameplay performance plan

Start with a repeatable quest replay based on the scene regression example. Use a known save and fixed inputs that move the player and camera. Hold internal resolution steady and disable adaptive resolution and interpolation for the comparison. Record median and 95th-percentile frame time.

Measure Vulkan submissions, color and depth readbacks, and GPU wait time. Count JIT compilations, interpreter fallbacks, and VFPU helper calls by opcode. Time synchronous guest callbacks.

- If GPU waits dominate, identify the readback callers. Reuse current CPU copies, keep common draws GPU-side, and combine required color and depth copies into one submission. Verify framebuffer and depth output on scenes with mixed CPU and GPU draws.
- If VFPU helpers dominate, compile the most frequent vector operations with default prefixes. Preserve register overlap and prefix resets, and compare output bits against the interpreter.
- If callbacks dominate, give them a JIT execution path that stops at the return sentinel and preserves the instruction limit, nested calls, and the interrupted thread's state.

The boot and name-entry smoke test measured about 14% less wall time with block chaining enabled. Establish an in-quest baseline before using that result to predict gameplay gains.
