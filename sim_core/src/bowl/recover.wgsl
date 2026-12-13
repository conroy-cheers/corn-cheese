// The invalid ID is sticky until reset. Restore the complete last accepted
// tick, including history, knots and thermal reservoirs, without a CPU fence.
@group(0) @binding(2) var<storage, read_write> oldFood: array<Parcel>;
@group(0) @binding(6) var<storage, read_write> oldLinks: array<Link>;
@group(0) @binding(7) var<storage, read_write> oldThreads: array<Thread>;
@group(0) @binding(8) var<storage, read_write> oldMotor: Motor;

@compute @workgroup_size(64)
fn recover(@builtin(global_invocation_id) id: vec3u) {
    if atomicLoad(&motor.invalid)==0u {
        return;
    }
    let i = id.x;
    if i<u.counts.x {
        food[i] = oldFood[i];
    }
    if i<u.counts.y*3u {
        links[i] = oldLinks[i];
        strands[i] = oldThreads[i];
    }
    if i==0u {
        motor.pose = oldMotor.pose;
        motor.prior = oldMotor.prior;
        motor.speed = oldMotor.speed;
        motor.angles = oldMotor.angles;
        motor.stats = oldMotor.stats;
        atomicStore(&motor.span, atomicLoad(&oldMotor.span));
        atomicStore(&motor.longStrands, atomicLoad(&oldMotor.longStrands));
        motor.report = oldMotor.report;
        motor.load = oldMotor.load;
        atomicStore(&motor.spawned, atomicLoad(&oldMotor.spawned));
        atomicStore(&motor.broken, atomicLoad(&oldMotor.broken));
        atomicStore(&motor.returned, atomicLoad(&oldMotor.returned));
    }
}
